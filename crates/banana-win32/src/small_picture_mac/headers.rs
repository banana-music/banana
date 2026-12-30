//! Limit what reaches the native image decoder to ordinary, bounded local pictures.

use std::io::Cursor;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const SOI: &[u8] = b"\xff\xd8";
const MAX_SIDE: u32 = 4096;
const MAX_SCANS: usize = 100;
const MAX_PROFILE_BYTES: usize = 4 * 1024 * 1024;

pub(super) struct Picture {
    pub original: (u32, u32),
    pub encoded_len: usize,
    pub small: (u32, u32),
    pub profile: Option<Vec<u8>>,
}

pub(super) fn read(bytes: &[u8], edge: u32) -> Option<Picture> {
    if edge == 0 {
        return None;
    }
    if bytes.starts_with(PNG) {
        png(bytes, edge)
    } else if bytes.starts_with(SOI) && !turned_jpeg(bytes) {
        jpeg(bytes, edge)
    } else {
        None
    }
}

fn fit((width, height): (u32, u32), edge: u32) -> Option<(u32, u32)> {
    let short = width.min(height);
    if short <= edge || width.max(height) > MAX_SIDE {
        return None;
    }
    let scale = |side| (side * edge + short / 2) / short;
    Some((scale(width), scale(height)))
}

fn png(bytes: &[u8], edge: u32) -> Option<Picture> {
    let (encoded_len, has_profile) = png_chunks(bytes)?;
    let mut decoder = png::Decoder::new(Cursor::new(&bytes[..encoded_len]));
    decoder.set_ignore_text_chunk(true);
    decoder.set_transformations(png::Transformations::EXPAND);
    let header = decoder.read_header_info().ok()?;
    let original = (header.width, header.height);
    let small = fit(original, edge)?;
    let mut reader = decoder.read_info().ok()?;

    // Read through the compressed pixels before using the native decoder. Reading rows also lets us
    // accept a picture with an alpha channel when every pixel is opaque, without a full pixel buffer.
    let (color, depth) = reader.output_color_type();
    let pixel_bytes = color.samples()
        * if depth == png::BitDepth::Sixteen {
            2
        } else {
            1
        };
    let alpha_bytes = match color {
        png::ColorType::Rgba => pixel_bytes / 4,
        png::ColorType::GrayscaleAlpha => pixel_bytes / 2,
        _ => 0,
    };
    while let Some(row) = reader.next_interlaced_row().ok()? {
        if alpha_bytes != 0
            && row.data().chunks_exact(pixel_bytes).any(|pixel| {
                pixel[pixel_bytes - alpha_bytes..]
                    .iter()
                    .any(|&byte| byte != 255)
            })
        {
            return None;
        }
    }
    reader.finish().ok()?;
    let info = reader.info();
    let profile = info.icc_profile.as_deref();
    if has_profile != profile.is_some()
        || profile.is_some_and(|data| !rgb_profile(data))
        || (profile.is_some()
            && matches!(
                color,
                png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha
            ))
    {
        return None;
    }
    Some(Picture {
        original,
        encoded_len,
        small,
        profile: profile.map(<[u8]>::to_vec),
    })
}

// Check these chunks even if a decoder would ignore a misplaced or malformed one.
fn png_chunks(bytes: &[u8]) -> Option<(usize, bool)> {
    let mut rest = bytes.strip_prefix(PNG)?;
    let mut has_profile = false;
    while let [a, b, c, d, name @ ..] = rest {
        let length = usize::try_from(u32::from_be_bytes([*a, *b, *c, *d])).ok()?;
        let (kind, chunk) = name.split_at_checked(4)?;
        let (data, crc) = chunk.split_at_checked(length)?;
        rest = crc.get(4..)?;
        match kind {
            b"acTL" | b"fcTL" | b"fdAT" | b"cICP" | b"eXIf" => return None,
            b"gAMA" if data != 45_455u32.to_be_bytes() => return None,
            b"iCCP" if has_profile => return None,
            b"iCCP" => has_profile = true,
            b"IEND" => return (length == 0).then_some((bytes.len() - rest.len(), has_profile)),
            _ => {}
        }
    }
    None
}

/// Reads markers rather than hunting for their bytes inside ICC data, Exif or the compressed scans.
pub(super) fn jpeg(bytes: &[u8], edge: u32) -> Option<Picture> {
    let mut rest = bytes.strip_prefix(SOI)?;
    let mut frame = None;
    let mut scans = 0;
    let mut in_scan = false;
    let mut profile_parts = Vec::new();
    let mut profile_bytes = 0;
    while let Some(marker) = next_marker(&mut rest, in_scan) {
        if marker == 0xD9 {
            let (original, components) = frame?;
            let small = if edge == 0 {
                original
            } else {
                fit(original, edge)?
            };
            if scans == 0 {
                return None;
            }
            let profile = if profile_parts.is_empty() {
                None
            } else {
                let profile = profile_parts
                    .into_iter()
                    .collect::<Option<Vec<&[u8]>>>()?
                    .concat();
                if components != 3 || !rgb_profile(&profile) {
                    return None;
                }
                Some(profile)
            };
            return Some(Picture {
                original,
                encoded_len: bytes.len() - rest.len(),
                small,
                profile,
            });
        }

        let length = usize::from(u16::from_be_bytes(rest.get(..2)?.try_into().ok()?));
        let block = rest.get(2..length)?;
        rest = rest.get(length..)?;
        in_scan = false;
        match marker {
            0xC0..=0xC2 if frame.is_none() => {
                let [8, hh, hl, wh, wl, components @ (1 | 3), samples @ ..] = block else {
                    return None;
                };
                if samples.len() != usize::from(*components) * 3 {
                    return None;
                }
                let width = u32::from(u16::from_be_bytes([*wh, *wl]));
                let height = u32::from(u16::from_be_bytes([*hh, *hl]));
                if width.min(height) == 0
                    || width.max(height) > MAX_SIDE
                    || (edge != 0 && width.min(height) <= edge)
                {
                    return None;
                }
                frame = Some(((width, height), *components));
            }
            0xDA => {
                let (_, components) = frame?;
                let count = usize::from(*block.first()?);
                if count == 0 || count > usize::from(components) || block.len() != 1 + count * 2 + 3
                {
                    return None;
                }
                scans += 1;
                if scans > MAX_SCANS {
                    return None;
                }
                in_scan = true;
            }
            0xE2 if block.starts_with(b"ICC_PROFILE\0") => {
                let [part, total, content @ ..] = &block[12..] else {
                    return None;
                };
                if *part == 0 || part > total || content.is_empty() {
                    return None;
                }
                let count = usize::from(*total);
                if profile_parts.is_empty() {
                    profile_parts.resize(count, None);
                }
                if profile_parts.len() != count
                    || profile_parts[usize::from(*part) - 1]
                        .replace(content)
                        .is_some()
                {
                    return None;
                }
                profile_bytes += content.len();
                if profile_bytes > MAX_PROFILE_BYTES {
                    return None;
                }
            }
            0xC4 | 0xDB | 0xDD | 0xE0..=0xEF | 0xFE => {}
            _ => return None,
        }
    }
    None
}

fn next_marker(rest: &mut &[u8], in_scan: bool) -> Option<u8> {
    loop {
        let prefix = if in_scan {
            rest.iter().position(|&byte| byte == 0xFF)?
        } else {
            0
        };
        let mut mark = rest.get(prefix..)?.strip_prefix(&[0xFF])?;
        while let Some(next) = mark.strip_prefix(&[0xFF]) {
            mark = next;
        }
        let (&code, after) = mark.split_first()?;
        *rest = after;
        if !(in_scan && matches!(code, 0 | 0xD0..=0xD7)) {
            return Some(code);
        }
    }
}

/// Match Windows: look for the Exif orientation tag with a turned or mirrored value in either byte order.
fn turned_jpeg(jpeg: &[u8]) -> bool {
    jpeg[..jpeg.len().min(0x1_0000)].windows(10).any(|tag| {
        matches!(
            tag,
            [1, 0x12, 0, 3, 0, 0, 0, 1, 0, 2..=8] | [0x12, 1, 3, 0, 1, 0, 0, 0, 2..=8, 0]
        )
    })
}

fn rgb_profile(bytes: &[u8]) -> bool {
    (132..=MAX_PROFILE_BYTES).contains(&bytes.len())
        && bytes[16..20] == *b"RGB "
        && bytes[36..40] == *b"acsp"
        && u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize == bytes.len()
}
