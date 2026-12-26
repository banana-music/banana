//! A small JPEG copy of a cover, made with the picture decoders, scaler and encoder that come with Windows.
//!
//! A cover comes out of a music file, and nobody knows who made that. So only PNG and the common kinds of JPEG are read, only
//! by the two decoders in Windows' own `windowscodecs.dll`, and only up to [`MAX_SIDE`] pixels a side. A copy is made when it is
//! sure to look like its picture: a still, upright and opaque one in ordinary colours, whose colour profile comes along. Any
//! other picture, and any that Windows finds broken, gets no copy, and the caller goes on showing the picture itself.

use windows::Win32::Foundation::{E_FAIL, E_OUTOFMEMORY};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, CLSID_WICJpegDecoder, CLSID_WICJpegEncoder, CLSID_WICPngDecoder,
    GUID_WICPixelFormat8bppGray, GUID_WICPixelFormat8bppIndexed, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat48bppRGB, GUID_WICPixelFormat64bppRGBA,
    IWICBitmapDecoder, IWICBitmapEncoder, IWICBitmapFrameDecode, IWICColorContext,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeHighQualityCubic, WICBitmapPaletteTypeCustom, WICColorContextProfile,
    WICDecodeMetadataCacheOnDemand, WICJpegYCrCbSubsampling444,
};
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{GUID, Interface, PCWSTR, Result, w};

use crate::exclusive_audio::Com;

/// Longer pictures are left alone: a few bytes of a file can claim gigabytes of pixels.
const MAX_SIDE: u32 = 4096;
/// Far more scans than any program writes into a JPEG. Each one goes over the whole picture again, so a small file with
/// thousands of empty ones would keep Windows busy for minutes.
const MAX_SCANS: usize = 100;
/// High enough that the copy shows no trace of having been saved once more.
const QUALITY: f32 = 0.9;
/// The ways a file may hold its pixels. Print colours (CMYK) are not among them, because browsers turn them into screen
/// colours in another way than Windows does.
const ORDINARY: [GUID; 6] = [
    GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGRA,
    GUID_WICPixelFormat48bppRGB,
    GUID_WICPixelFormat64bppRGBA,
    GUID_WICPixelFormat8bppIndexed,
    GUID_WICPixelFormat8bppGray,
];

/// `picture`, the bytes of a JPEG or PNG file, as a JPEG whose shorter side is `edge` pixels long. `None` when the picture is
/// hardly longer than that, when the copy could look different, and when Windows cannot read it.
pub fn small_jpeg(picture: &[u8], edge: u32) -> Option<Vec<u8>> {
    let _com = Com::init()?;
    let small = read(picture, |width, height| {
        let short = width.min(height);
        let scaled = |side| (side * edge + short / 2) / short;
        (short * 4 > edge * 5).then(|| (scaled(width), scaled(height)))
    })
    .ok()??;
    let jpeg = write(&small).ok()?;
    (jpeg.len() < picture.len()).then_some(jpeg)
}

/// Pixels as blue, green and red bytes from the top left, and the profile that says which colours they stand for.
struct Pixels {
    width: u32,
    height: u32,
    bgr: Vec<u8>,
    profile: Option<IWICColorContext>,
}

/// One of the classes of `windowscodecs.dll`. Asking the factory for a decoder instead could bring one that another program
/// installed.
#[allow(unsafe_code)]
fn create<T: Interface>(class: &GUID) -> Result<T> {
    // SAFETY: the callers hold COM on this thread; this creates a plain in-process object.
    unsafe { CoCreateInstance(class, None, CLSCTX_INPROC_SERVER) }
}

/// The picture at the size that `fit` answers for its own. `None` when `fit` wants none, or the picture is not one that can
/// be copied.
#[allow(unsafe_code)]
fn read(picture: &[u8], fit: impl Fn(u32, u32) -> Option<(u32, u32)>) -> Result<Option<Pixels>> {
    let decoder: IWICBitmapDecoder = match picture {
        [0xFF, 0xD8, ..] if common_jpeg(picture) && !turned_jpeg(picture) => {
            create(&CLSID_WICJpegDecoder)?
        }
        [0x89, b'P', b'N', b'G', ..] if !special_png(picture) => create(&CLSID_WICPngDecoder)?,
        _ => return Ok(None),
    };
    let wic: IWICImagingFactory = create(&CLSID_WICImagingFactory)?;
    // SAFETY: COM is held on this thread. `picture` outlives the stream that reads it, and everything Windows fills in is a
    // live local or a buffer passed with its own length.
    unsafe {
        let file = wic.CreateStream()?;
        file.InitializeFromMemory(picture)?;
        decoder.Initialize(&file, WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        let kind = frame.GetPixelFormat()?;
        if width.max(height) > MAX_SIDE || !ORDINARY.contains(&kind) {
            return Ok(None);
        }
        let Some((width, height)) = fit(width, height) else {
            return Ok(None);
        };
        let profile = profile(&wic, &frame)?;
        // The copy has three colours, which the profile of a grey picture does not describe.
        if kind == GUID_WICPixelFormat8bppGray && profile.is_some() {
            return Ok(None);
        }
        let whole = wic.CreateFormatConverter()?;
        whole.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let small = wic.CreateBitmapScaler()?;
        small.Initialize(
            &whole,
            width,
            height,
            WICBitmapInterpolationModeHighQualityCubic,
        )?;
        let mut bgra = vec![0; width as usize * height as usize * 4];
        small.CopyPixels(std::ptr::null(), width * 4, &mut bgra)?;
        // A JPEG has no see-through pixels.
        if bgra.chunks_exact(4).any(|pixel| pixel[3] != 255) {
            return Ok(None);
        }
        Ok(Some(Pixels {
            width,
            height,
            bgr: bgra
                .chunks_exact(4)
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
                .collect(),
            profile,
        }))
    }
}

/// Whether a PNG moves, is stored turned, or describes its colours in a way the decoder does not read. All of that stands
/// before its pixels.
fn special_png(png: &[u8]) -> bool {
    let pixels = png.windows(4).position(|name| name == b"IDAT");
    png[..pixels.unwrap_or(png.len())]
        .windows(8)
        .any(|chunk| match &chunk[..4] {
            b"acTL" | b"cICP" | b"eXIf" => true,
            // The value every sRGB picture carries.
            b"gAMA" => chunk[4..] != 45_455u32.to_be_bytes(),
            _ => false,
        })
}

/// Whether a JPEG is baseline or progressive, with 8 bits a colour and at most [`MAX_SCANS`] scans. Windows also reads lossless
/// and arithmetic ones and gives them the same pixel format, so this has to be settled before it gets the file.
fn common_jpeg(jpeg: &[u8]) -> bool {
    let scans = jpeg.windows(2).filter(|mark| *mark == [0xFF, 0xDA]);
    if scans.count() > MAX_SCANS {
        return false;
    }
    // Blocks of a marker, the length and the data, up to the one that describes the picture.
    let mut rest = &jpeg[2..];
    while let [0xFF, marker, high, low, data @ ..] = rest {
        match marker {
            0xC0..=0xC2 => return data.first() == Some(&8),
            // Tables, comments and what programs add.
            0xC4 | 0xDB | 0xDD | 0xE0..=0xEF | 0xFE => {
                let length = usize::from(u16::from_be_bytes([*high, *low]));
                rest = rest.get(2 + length..).unwrap_or_default();
            }
            _ => return false,
        }
    }
    false
}

/// Whether a JPEG says that its picture is stored turned or mirrored: the Exif tag 0x0112 with another value than 1, in either
/// byte order. Exif comes first in the file, in a block of at most 64 KB.
fn turned_jpeg(jpeg: &[u8]) -> bool {
    jpeg[..jpeg.len().min(0x1_0000)].windows(10).any(|tag| {
        matches!(
            tag,
            [1, 0x12, 0, 3, 0, 0, 0, 1, 0, 2..=8] | [0x12, 1, 3, 0, 1, 0, 0, 0, 2..=8, 0]
        )
    })
}

/// The colour profile inside the file.
#[allow(unsafe_code)]
fn profile(
    wic: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
) -> Result<Option<IWICColorContext>> {
    let mut count = 0;
    // SAFETY: the first call only counts. The second fills exactly as many objects, made here.
    unsafe {
        frame.GetColorContexts(&mut [], &mut count)?;
        let mut found = Vec::new();
        for _ in 0..count {
            found.push(Some(wic.CreateColorContext()?));
        }
        frame.GetColorContexts(&mut found, &mut count)?;
        Ok(found.into_iter().flatten().find(|context| {
            context
                .GetType()
                .is_ok_and(|kind| kind == WICColorContextProfile)
        }))
    }
}

#[allow(unsafe_code)]
fn write(picture: &Pixels) -> Result<Vec<u8>> {
    let encoder: IWICBitmapEncoder = create(&CLSID_WICJpegEncoder)?;
    // SAFETY: COM is held on this thread. Everything Windows fills in is a live local, and each buffer is passed with its own
    // length.
    unsafe {
        let file = SHCreateMemStream(None).ok_or(E_OUTOFMEMORY)?;
        encoder.Initialize(&file, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let (frame, options) = (frame.ok_or(E_FAIL)?, options.ok_or(E_FAIL)?);
        set(&options, w!("ImageQuality"), QUALITY.into())?;
        // Colours keep the full resolution: a red edge would be soft otherwise.
        set(
            &options,
            w!("JpegYCrCbSubsampling"),
            (WICJpegYCrCbSubsampling444.0 as u8).into(),
        )?;
        frame.Initialize(&options)?;
        frame.SetSize(picture.width, picture.height)?;
        frame.SetPixelFormat(&mut { GUID_WICPixelFormat24bppBGR })?;
        if picture.profile.is_some() {
            frame.SetColorContexts(std::slice::from_ref(&picture.profile))?;
        }
        frame.WritePixels(picture.height, picture.width * 3, &picture.bgr)?;
        frame.Commit()?;
        encoder.Commit()?;

        let mut length = 0;
        file.Seek(0, STREAM_SEEK_END, Some(&mut length))?;
        file.Seek(0, STREAM_SEEK_SET, None)?;
        let mut jpeg = vec![0; length as usize];
        let mut got = 0;
        file.Read(jpeg.as_mut_ptr().cast(), length as u32, Some(&mut got))
            .ok()?;
        if u64::from(got) != length {
            return Err(E_FAIL.into());
        }
        Ok(jpeg)
    }
}

#[allow(unsafe_code)]
fn set(options: &IPropertyBag2, name: PCWSTR, value: VARIANT) -> Result<()> {
    let option = PROPBAG2 {
        pstrName: windows::core::PWSTR(name.as_ptr().cast_mut()),
        ..Default::default()
    };
    // SAFETY: one option and one value, both alive during the call. The name is a static string that is only read.
    unsafe { options.Write(1, &option, &value) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four flat fields: red and green above, blue and white below.
    fn fields(width: u32, height: u32) -> Vec<u8> {
        let _com = Com::init().unwrap();
        let bgr = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x * 2 < width, y * 2 < height)))
            .flat_map(|field| match field {
                (true, true) => [0, 0, 255],
                (false, true) => [0, 255, 0],
                (true, false) => [255, 0, 0],
                (false, false) => [255, 255, 255],
            })
            .collect();
        write(&Pixels {
            width,
            height,
            bgr,
            profile: None,
        })
        .unwrap()
    }

    fn whole(picture: &[u8]) -> Pixels {
        read(picture, |width, height| Some((width, height)))
            .unwrap()
            .unwrap()
    }

    fn block(marker: u8, data: &[u8]) -> Vec<u8> {
        let length = u16::try_from(data.len() + 2).unwrap().to_be_bytes();
        [&[0xFF, marker], &length[..], data].concat()
    }

    /// `jpeg` with one more block of data after its start.
    fn with_block(jpeg: &[u8], marker: u8, data: &[u8]) -> Vec<u8> {
        [&jpeg[..2], &block(marker, data), &jpeg[2..]].concat()
    }

    /// A valid black JPEG of 1000 by 1000 pixels, of the kind that `marker` stands for. Each scan is its three settings and
    /// its data.
    fn black(marker: u8, bits: u8, parts: u8, scans: &[([u8; 3], Vec<u8>)]) -> Vec<u8> {
        let [high, low] = 1000u16.to_be_bytes();
        let header = [bits, high, low, high, low, parts].into_iter();
        let progressive = marker == 0xC2;
        // The only code of each table is the bit 0. In the second it says that the rest of a block is empty, or, in a
        // progressive picture, the rest of up to 32,767 blocks.
        let code =
            |table: u8, means: u8| block(0xC4, &[&[table, 1][..], &[0; 15], &[means]].concat());
        let mut file = [
            vec![0xFF, 0xD8],
            block(0xDB, &[&[0u8][..], &[1; 64]].concat()),
            block(
                marker,
                &header
                    .chain((1..=parts).flat_map(|part| [part, 0x11, 0]))
                    .collect::<Vec<_>>(),
            ),
            code(0, 0),
            code(0x10, if progressive { 0xE0 } else { 0 }),
        ]
        .concat();
        for (settings, data) in scans {
            let mut start = vec![parts];
            start.extend((1..=parts).flat_map(|part| [part, 0]));
            start.extend(settings);
            file.extend(block(0xDA, &start));
            file.extend(data);
        }
        file.extend([0xFF, 0xD9]);
        file
    }

    #[test]
    fn the_shorter_side_gets_the_wanted_length_and_the_picture_stays_the_same() {
        let _com = Com::init().unwrap();
        for (width, height) in [(1280, 720), (720, 1280), (1000, 1000)] {
            let copy = small_jpeg(&fields(width, height), 400).unwrap();
            let small = whole(&copy);
            assert_eq!(small.width.min(small.height), 400);
            assert_eq!(
                small.width.max(small.height),
                width.max(height) * 400 / width.min(height)
            );
            let at = |x: u32, y: u32| {
                let start = ((y * small.width + x) * 3) as usize;
                <[u8; 3]>::try_from(&small.bgr[start..start + 3]).unwrap()
            };
            let (left, right) = (small.width / 4, small.width * 3 / 4);
            let (top, bottom) = (small.height / 4, small.height * 3 / 4);
            for (got, wanted) in [
                (at(left, top), [0, 0, 255]),
                (at(right, top), [0, 255, 0]),
                (at(left, bottom), [255, 0, 0]),
                (at(right, bottom), [255, 255, 255]),
            ] {
                let far = got.iter().zip(&wanted).any(|(a, b)| a.abs_diff(*b) > 3);
                assert!(!far, "{width}x{height}: {got:?} is not {wanted:?}");
            }
        }
    }

    #[test]
    fn a_png_gets_a_copy_unless_that_would_lose_something() {
        let _com = Com::init().unwrap();
        let png = &include_bytes!("../../../assets/brand/installer/setup-side.png")[..];
        let copy = small_jpeg(png, 200).unwrap();
        let (before, after) = (whole(png), whole(&copy));
        assert_eq!((before.width, before.height), (492, 942));
        assert_eq!((after.width, after.height), (200, 383));

        // See-through corners.
        let icon =
            include_bytes!("../../../assets/brand/app-icons/png/yellow/icon-yellow-1024.png");
        assert!(small_jpeg(icon, 400).is_none());
        // Moving, turned, or with colours of another kind.
        let pixels = png.windows(4).position(|name| name == b"IDAT").unwrap() - 4;
        let with = |chunk: &[u8]| [&png[..pixels], chunk, &png[pixels..]].concat();
        for chunk in [
            &b"acTL----"[..],
            b"cICP----",
            b"eXIf----",
            b"gAMA\0\0\0\x01",
        ] {
            assert!(special_png(&with(chunk)), "{chunk:?}");
            assert!(small_jpeg(&with(chunk), 200).is_none(), "{chunk:?}");
        }
        assert!(!special_png(&with(b"gAMA\0\0\xB1\x8F")));
    }

    #[test]
    fn only_the_common_kinds_of_jpeg_get_a_copy() {
        let copied = |jpeg: Vec<u8>| small_jpeg(&jpeg, 100).is_some();
        // 125 by 125 blocks of 8 by 8 pixels, two codes for each colour of each.
        let whole = [([0, 63, 0], vec![0u8; 125 * 125 * 3 / 4 + 1])];
        assert!(copied(black(0xC0, 8, 3, &whole)));
        assert!(copied(black(0xC1, 8, 3, &whole)));
        // 12 bits, arithmetic coding, and lossless, which has a code for each pixel.
        assert!(!copied(black(0xC1, 12, 3, &whole)));
        assert!(!copied(black(0xC9, 8, 3, &[([0, 63, 0], vec![0; 60_000])])));
        let pixels = vec![0; 1000 * 1000 * 3 / 8 + 1];
        assert!(!copied(black(0xC3, 8, 3, &[([1, 0, 0], pixels)])));

        // Progressive: the first scan is the picture, and all others say that they have nothing to add.
        let scans = |count: usize| {
            let mut scans = vec![([0, 0, 0], vec![0u8; 125 * 125 / 8 + 1])];
            scans.resize(count, ([1, 63, 0], vec![0x7F, 0xFF, 0]));
            black(0xC2, 8, 1, &scans)
        };
        assert!(copied(scans(10)));
        assert!(copied(scans(MAX_SCANS)));
        assert!(!copied(scans(MAX_SCANS + 1)));
        assert!(!copied(scans(3000)));

        // Any other block before the picture is described, and none that describes it.
        assert!(!copied(with_block(&black(0xC0, 8, 3, &whole), 0xCC, &[0])));
        assert!(!common_jpeg(&[0xFF, 0xD8, 0xFF, 0xC4, 0, 0, 0xFF, 0xC0]));
        assert!(!common_jpeg(&[
            0xFF, 0xD8, 0xFF, 0xE0, 0xFF, 0xFF, 0xFF, 0xC0
        ]));
    }

    #[test]
    fn a_turned_jpeg_gets_no_copy() {
        let jpeg = fields(1000, 1000);
        // Exif with a single entry, the orientation, in both byte orders.
        let exif = |turn: u8, small_end_first: bool| {
            let mut data = b"Exif\0\0".to_vec();
            data.extend(if small_end_first {
                *b"II\x2A\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0"
            } else {
                *b"MM\0\x2A\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01"
            });
            data.extend(if small_end_first {
                [turn, 0]
            } else {
                [0, turn]
            });
            data.extend([0; 6]);
            with_block(&jpeg, 0xE1, &data)
        };
        for order in [true, false] {
            assert!(small_jpeg(&exif(1, order), 400).is_some());
            assert!(small_jpeg(&exif(6, order), 400).is_none());
        }
    }

    #[test]
    fn the_copy_keeps_the_colour_profile() {
        let folder = std::env::var("SystemRoot").unwrap();
        let profile = std::fs::read(format!(
            "{folder}\\System32\\spool\\drivers\\color\\sRGB Color Space Profile.icm"
        ))
        .unwrap();
        let block = [&b"ICC_PROFILE\0\x01\x01"[..], &profile].concat();
        let copy = small_jpeg(&with_block(&fields(1000, 1000), 0xE2, &block), 400).unwrap();
        assert!(copy.windows(profile.len()).any(|part| part == profile));
        let plain = small_jpeg(&fields(1000, 1000), 400).unwrap();
        assert!(!plain.windows(11).any(|part| part == b"ICC_PROFILE"));
    }

    #[test]
    fn a_picture_that_is_small_or_cannot_be_read_gets_no_copy() {
        assert!(small_jpeg(&fields(500, 900), 400).is_none());
        assert!(small_jpeg(&fields(520, 900), 400).is_some());
        assert!(small_jpeg(&fields(4097, 600), 400).is_none());
        let jpeg = fields(1000, 1000);
        for bad in [&b""[..], b"\xFF\xD8", b"\x89PNG", b"GIF89a", &jpeg[..200]] {
            assert!(small_jpeg(bad, 400).is_none());
        }
    }
    /// Reads `picture` as the app would a cover. It may give no copy or a proper one, and nothing else.
    fn stands(picture: &[u8]) {
        let _com = Com::init().unwrap();
        if let Some(copy) = small_jpeg(picture, 100) {
            let small = whole(&copy);
            assert_eq!(small.width.min(small.height), 100);
        }
    }

    #[test]
    fn hostile_files_get_no_copy() {
        let fixtures = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../banana-library/tests/fixtures"
        );
        let mut tried = 0;
        for folder in ["hostile", "good", "art"] {
            for entry in std::fs::read_dir(format!("{fixtures}/{folder}")).unwrap() {
                let path = entry.unwrap().path();
                let file = std::fs::read(&path).unwrap();
                assert!(small_jpeg(&file, 10).is_none(), "{path:?}");
                tried += 1;
            }
        }
        assert!(tried > 15);
    }

    #[test]
    fn a_picture_that_lies_about_its_size_or_is_damaged_does_no_harm() {
        let jpeg = fields(640, 520);
        // Height and width stand five bytes into the frame header.
        let size = jpeg
            .windows(2)
            .position(|mark| mark == [0xFF, 0xC0])
            .unwrap()
            + 5;
        for claimed in [[0xFF; 4], [0x10, 0, 0x10, 0], [0, 1, 0x10, 0], [0; 4]] {
            let mut lying = jpeg.clone();
            lying[size..size + 4].copy_from_slice(&claimed);
            stands(&lying);
        }
        let png = &include_bytes!("../../../assets/brand/installer/setup-side.png")[..];
        for claimed in [[0xFF; 8], [0, 0, 0x10, 0, 0, 0, 0x10, 0], [0; 8]] {
            let mut lying = png.to_vec();
            lying[16..24].copy_from_slice(&claimed);
            stands(&lying);
        }
        for whole in [&jpeg[..], png] {
            for at in (0..whole.len()).step_by(whole.len() / 80) {
                stands(&whole[..at]);
                let mut damaged = whole.to_vec();
                damaged[at] ^= 0x55;
                stands(&damaged);
            }
        }
    }
}
