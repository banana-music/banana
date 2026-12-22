//! An artist's motion header: reads Apple's HLS playlists and downloads the one MP4 file behind a chosen rendition.
//!
//! Apple's motion artwork is silent and unencrypted, and each rendition is one fragmented MP4 addressed by byte ranges, so
//! the whole file plays in an ordinary `<video>` element. Anything else (another codec, a key, more than one file) is
//! refused rather than guessed at. The bytes stay in memory; nothing here touches the disk.

use crate::art::{ArtError, ArtFetcher};
use banana_api::apple_json::MotionUrl;

/// Largest playlist read. Apple's master playlist with 29 renditions is about 15 KB.
pub const MAX_PLAYLIST_BYTES: u64 = 256 * 1024;
/// Largest clip held. Apple asks for 8 to 75 seconds; 75 seconds of the 1080p rendition used is about 37 MB.
pub const MAX_CLIP_BYTES: u64 = 48 * 1024 * 1024;
/// Rendition widths: the header is drawn from the large one only when it is wider than the small one.
const WIDE_WIDTH: u32 = 1920;
const NARROW_WIDTH: u32 = 1280;

/// The clip behind `master`: its H.264 rendition at 1920 (`wide`) or 1280 pixels, else the nearest below, at the lowest
/// bit rate. `wanted` is asked between reads, so a download nobody waits for stops.
pub fn fetch_clip(
    fetcher: &dyn ArtFetcher,
    master: &MotionUrl,
    wide: bool,
    wanted: &dyn Fn() -> bool,
) -> Result<Vec<u8>, ArtError> {
    let playlist = |url: &MotionUrl| -> Result<String, ArtError> {
        let bytes = fetcher.fetch_motion(url, MAX_PLAYLIST_BYTES, wanted)?;
        if bytes.len() as u64 > MAX_PLAYLIST_BYTES {
            return Err(ArtError::TooLarge);
        }
        String::from_utf8(bytes).map_err(|_| ArtError::Fetch)
    };
    let target = if wide { WIDE_WIDTH } else { NARROW_WIDTH };
    let variant = pick_variant(&playlist(master)?, target)
        .and_then(|reference| master.join(&reference))
        .ok_or(ArtError::Fetch)?;
    let file = single_file(&playlist(&variant)?)
        .and_then(|reference| variant.join(&reference))
        .filter(|url| url.as_str().ends_with(".mp4"))
        .ok_or(ArtError::Fetch)?;
    let clip = fetcher.fetch_motion(&file, MAX_CLIP_BYTES, wanted)?;
    if clip.len() as u64 > MAX_CLIP_BYTES {
        return Err(ArtError::TooLarge);
    }
    // An MP4 file opens with its `ftyp` box.
    if clip.get(4..8) != Some(b"ftyp") {
        return Err(ArtError::Fetch);
    }
    Ok(clip)
}

/// The value of one attribute of an HLS tag, without its quotes. Commas inside quotes do not end a value.
fn attribute<'a>(list: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = list;
    while let Some((key, after)) = rest.split_once('=') {
        let (value, next) = match after.strip_prefix('"') {
            Some(quoted) => {
                let (value, next) = quoted.split_once('"')?;
                (value, next.strip_prefix(',').unwrap_or(next))
            }
            None => after.split_once(',').unwrap_or((after, "")),
        };
        if key.trim() == name {
            return Some(value);
        }
        rest = next;
    }
    None
}

/// The address of the rendition to play in a master playlist.
fn pick_variant(master: &str, target: u32) -> Option<String> {
    let mut lines = master.lines().map(str::trim);
    let mut found: Vec<(u32, u64, &str)> = Vec::new();
    while let Some(line) = lines.next() {
        let Some(list) = line.strip_prefix("#EXT-X-STREAM-INF:") else {
            continue;
        };
        let address = lines.find(|next| !next.is_empty() && !next.starts_with('#'))?;
        let h264 = attribute(list, "CODECS").is_some_and(|codecs| codecs.starts_with("avc1."));
        let width = attribute(list, "RESOLUTION")
            .and_then(|size| size.split_once('x'))
            .and_then(|(width, _)| width.parse::<u32>().ok());
        let rate = attribute(list, "BANDWIDTH").and_then(|rate| rate.parse::<u64>().ok());
        if let (true, Some(width), Some(rate)) = (h264, width, rate)
            && width <= WIDE_WIDTH
        {
            found.push((width, rate, address));
        }
    }
    // At or below the target: the widest, then the lowest bit rate. Only wider ones: the narrowest of them.
    found
        .into_iter()
        .min_by_key(|&(width, rate, _)| {
            if width <= target {
                (0, u32::MAX - width, rate)
            } else {
                (1, width, rate)
            }
        })
        .map(|(_, _, address)| address.to_owned())
}

/// The one file a media playlist plays: its `EXT-X-MAP` header and every segment name the same address. A playlist that
/// is encrypted, has no header or uses several files is refused.
fn single_file(media: &str) -> Option<String> {
    let mut header = None;
    let mut segments = Vec::new();
    for line in media.lines().map(str::trim) {
        if let Some(list) = line.strip_prefix("#EXT-X-KEY:") {
            if attribute(list, "METHOD") != Some("NONE") {
                return None;
            }
        } else if let Some(list) = line.strip_prefix("#EXT-X-MAP:") {
            let address = attribute(list, "URI")?;
            if header
                .replace(address)
                .is_some_and(|first| first != address)
            {
                return None;
            }
        } else if line.starts_with("#EXT-X-STREAM-INF:") {
            return None;
        } else if !line.is_empty() && !line.starts_with('#') {
            segments.push(line);
        }
    }
    let file = header?;
    (!segments.is_empty() && segments.iter().all(|segment| *segment == file))
        .then(|| file.to_owned())
}

#[cfg(test)]
mod tests;
