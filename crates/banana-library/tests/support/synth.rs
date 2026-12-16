//! Std-only WAV tone writer for the Banana library tests.
//!
//! Include it from an integration test with:
//!
//! ```ignore
//! #[path = "support/synth.rs"]
//! mod synth;
//! ```
//!
//! Every file is synthesized from a sine wave, so tests never need recorded
//! audio, ffmpeg, or any extra crate. Samples are 16-bit little-endian PCM at
//! 12.5% of full scale (peak 4096), matching the committed Wave 5 fixtures.

#![allow(dead_code)]

use std::f64::consts::PI;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

/// Peak amplitude of the generated sine, as a fraction of full scale.
pub const TONE_AMPLITUDE: f64 = 0.125;

/// Number of PCM frames for `secs` at `sample_rate`, rounded to nearest.
pub fn frame_count(sample_rate: u32, secs: f32) -> u64 {
    if secs <= 0.0 {
        return 0;
    }
    (sample_rate as f64 * secs as f64).round() as u64
}

/// Writes a mono 16-bit PCM WAV of a sine tone to `path`.
///
/// `sample_rate` is in Hz, `secs` is the duration in seconds, and `hz` is the
/// tone frequency. Uses channel count 1, no tags, and a standard 44-byte
/// header. Returns an I/O error if the file cannot be created or written.
pub fn write_tone_wav(path: &Path, sample_rate: u32, secs: f32, hz: f32) -> io::Result<()> {
    write_pcm_wav(path, sample_rate, secs, hz, 1, None)
}

/// Writes a stereo 16-bit PCM WAV with the same sine in both channels.
pub fn write_stereo_tone_wav(
    path: &Path,
    sample_rate: u32,
    secs: f32,
    hz: f32,
) -> io::Result<()> {
    write_pcm_wav(path, sample_rate, secs, hz, 2, None)
}

/// Writes a mono 16-bit PCM WAV with RIFF INFO title, artist, and album tags.
///
/// Any `None` field is omitted. Strings are written as Latin-1 bytes, which
/// covers the plain ASCII tags used by tests.
pub fn write_tagged_tone_wav(
    path: &Path,
    sample_rate: u32,
    secs: f32,
    hz: f32,
    title: Option<&str>,
    artist: Option<&str>,
    album: Option<&str>,
) -> io::Result<()> {
    let info = InfoTags {
        title,
        artist,
        album,
    };
    write_pcm_wav(path, sample_rate, secs, hz, 1, Some(info))
}

/// Builds the bytes of a mono 16-bit PCM sine WAV without touching the disk.
///
/// Useful for tests that need an in-memory WAV payload.
pub fn tone_wav_bytes(sample_rate: u32, secs: f32, hz: f32) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    write_wav(&mut out, sample_rate, secs, hz, 1, None)?;
    Ok(out)
}

#[derive(Clone, Copy)]
struct InfoTags<'a> {
    title: Option<&'a str>,
    artist: Option<&'a str>,
    album: Option<&'a str>,
}

fn write_pcm_wav(
    path: &Path,
    sample_rate: u32,
    secs: f32,
    hz: f32,
    channels: u16,
    info: Option<InfoTags<'_>>,
) -> io::Result<()> {
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    write_wav(&mut writer, sample_rate, secs, hz, channels, info)?;
    writer.flush()
}

fn info_chunk(tag: &[u8; 4], value: &str) -> Vec<u8> {
    let bytes = value.as_bytes();
    let size = bytes.len() as u32 + 1; // NUL terminator counted in the chunk size
    let padded = (size + size % 2) as usize;
    let mut chunk = Vec::with_capacity(8 + padded);
    chunk.extend_from_slice(tag);
    chunk.extend_from_slice(&size.to_le_bytes());
    chunk.extend_from_slice(bytes);
    chunk.push(0);
    if size % 2 == 1 {
        chunk.push(0); // pad byte so the next chunk starts on an even offset
    }
    chunk
}

fn build_info_list(info: InfoTags<'_>) -> Vec<u8> {
    let mut chunks = Vec::new();
    if let Some(title) = info.title {
        chunks.extend_from_slice(&info_chunk(b"INAM", title));
    }
    if let Some(artist) = info.artist {
        chunks.extend_from_slice(&info_chunk(b"IART", artist));
    }
    if let Some(album) = info.album {
        chunks.extend_from_slice(&info_chunk(b"IPRD", album));
    }
    if chunks.is_empty() {
        return Vec::new();
    }
    let list_size = 4 + chunks.len() as u32; // "INFO" + subchunks
    let mut list = Vec::with_capacity(8 + list_size as usize);
    list.extend_from_slice(b"LIST");
    list.extend_from_slice(&list_size.to_le_bytes());
    list.extend_from_slice(b"INFO");
    list.extend_from_slice(&chunks);
    list
}

fn write_wav<W: Write>(
    writer: &mut W,
    sample_rate: u32,
    secs: f32,
    hz: f32,
    channels: u16,
    info: Option<InfoTags<'_>>,
) -> io::Result<()> {
    let channels = channels.max(1);
    let frames = frame_count(sample_rate, secs);
    let bytes_per_sample = 2u16;
    let block_align = channels * bytes_per_sample;
    let data_bytes = frames
        .checked_mul(block_align as u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "WAV data exceeds 4 GiB"))?;
    let list = match info {
        Some(tags) => build_info_list(tags),
        None => Vec::new(),
    };
    let riff_size = 4u32
        .checked_add(8 + 16)
        .and_then(|v| v.checked_add(list.len() as u32))
        .and_then(|v| v.checked_add(8 + data_bytes))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "WAV size overflows RIFF"))?;

    writer.write_all(b"RIFF")?;
    writer.write_all(&riff_size.to_le_bytes())?;
    writer.write_all(b"WAVE")?;
    writer.write_all(b"fmt ")?;
    writer.write_all(&16u32.to_le_bytes())?;
    writer.write_all(&1u16.to_le_bytes())?; // PCM
    writer.write_all(&channels.to_le_bytes())?;
    writer.write_all(&sample_rate.to_le_bytes())?;
    writer.write_all(&(sample_rate * block_align as u32).to_le_bytes())?;
    writer.write_all(&block_align.to_le_bytes())?;
    writer.write_all(&16u16.to_le_bytes())?;
    writer.write_all(&list)?;
    writer.write_all(b"data")?;
    writer.write_all(&data_bytes.to_le_bytes())?;

    let mut buf = Vec::with_capacity(4096 * block_align as usize);
    for i in 0..frames {
        let sample = ((2.0 * PI * hz as f64 * i as f64 / sample_rate as f64).sin()
            * TONE_AMPLITUDE
            * i16::MAX as f64)
            .round() as i16;
        for _ in 0..channels {
            buf.extend_from_slice(&sample.to_le_bytes());
        }
        if buf.len() >= 4096 * block_align as usize {
            writer.write_all(&buf)?;
            buf.clear();
        }
    }
    if !buf.is_empty() {
        writer.write_all(&buf)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_matches_pcm_layout() {
        let bytes = tone_wav_bytes(44100, 1.0, 440.0).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 44100);
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 1);
        assert_eq!(bytes.len(), 44 + 44100 * 2);
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 88200);
    }

    #[test]
    fn stereo_doubles_data_size() {
        let dir = std::env::temp_dir().join(format!("banana-synth-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stereo.wav");
        write_stereo_tone_wav(&path, 48000, 1.0, 440.0).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 44 + 48000 * 4);
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
