//! Opus: the decoder (libopus) and what a file's header asks of a player.

use std::sync::LazyLock;

use banana_core::player::UnavailableReason::{self, UnsupportedFormat};
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::formats::SeekTo;
use symphonia::core::units::{Duration, Timestamp};
use symphonia_adapter_libopus::OpusDecoder;

/// Opus always decodes at this rate, whatever the song was recorded at, and an Ogg file counts its time in it.
const RATE: u64 = 48_000;
/// How far before the wanted place a seek starts to decode. The decoder needs 80 ms to settle, or the first sound is a burst
/// of noise. The rest is a page, a second in most files: the reader can only place the last page of a file when it has seen
/// the one before it.
const PREROLL: Duration = Duration::new(48_000 + 3_840);
/// A header gain further than this from zero is taken as a broken value, as with a loudness tag.
const MAX_GAIN_DB: f32 = 60.0;

/// Symphonia's own decoders and libopus.
pub(crate) fn codecs() -> &'static CodecRegistry {
    static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder::<OpusDecoder>();
        codecs
    });
    &CODECS
}

/// One Opus song: where its sound begins, and the gain that belongs to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Song {
    /// The first timestamp in the file.
    first: Timestamp,
    /// The timestamp at which the song begins. The samples before it only warm the decoder up.
    start: Timestamp,
    /// The header's own gain as a factor. Every player has to apply it, so it is part of the song and not of normalization.
    pub(crate) gain: f32,
}

impl Song {
    /// Reads the identification header (RFC 7845, section 5.1). Only one mono or stereo stream can be played.
    pub(crate) fn read(header: &[u8], first: Timestamp) -> Result<Self, UnavailableReason> {
        let (Some(b"OpusHead"), Some(fixed)) = (header.get(..8), header.get(8..19)) else {
            return Err(UnsupportedFormat);
        };
        // Versions up to 15 keep this layout. An MP4 file has version 0, with its numbers in the other byte order.
        if !(1..=15).contains(&fixed[0]) {
            return Err(UnsupportedFormat);
        }
        let channels = fixed[1];
        let single = match fixed[10] {
            0 => true,
            // One stream, and the channels in their usual order.
            _ => {
                header
                    .get(19..21)
                    .is_some_and(|streams| streams == [1, channels.saturating_sub(1)])
                    && header.get(21..21 + usize::from(channels))
                        == [0, 1].get(..usize::from(channels))
            }
        };
        if !(1..=2).contains(&channels) || !single {
            return Err(UnsupportedFormat);
        }
        let skip = u16::from_le_bytes([fixed[2], fixed[3]]);
        let gain_db = f32::from(i16::from_le_bytes([fixed[8], fixed[9]])) / 256.0;
        Ok(Self {
            first,
            start: first.saturating_add(Duration::new(u64::from(skip))),
            gain: if gain_db.abs() <= MAX_GAIN_DB {
                10.0_f32.powf(gain_db / 20.0)
            } else {
                1.0
            },
        })
    }

    pub(crate) fn start(&self) -> Timestamp {
        self.start
    }

    /// Where to seek in the file for a place in the song, and the timestamp from which it is heard.
    pub(crate) fn seek(&self, position_ms: u32, track_id: u32) -> (SeekTo, Timestamp) {
        let into = Duration::new(u64::from(position_ms) * RATE / 1_000);
        let target = self.start.saturating_add(into);
        let ts = target.saturating_sub(PREROLL).max(self.first);
        (SeekTo::Timestamp { ts, track_id }, target)
    }
}

/// A libopus decoder that hands over every sample. The adapter would cut the start of a song too, but from the first packet
/// alone, and it would do so again after a seek; [`Song::start`] says where to begin instead.
pub(crate) fn decoder(
    params: &AudioCodecParameters,
) -> symphonia::core::errors::Result<Box<dyn AudioDecoder>> {
    let mut params = params.clone();
    params.extra_data = None;
    codecs().make_audio_decoder(&params, &Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(channels: u8, skip: u16, gain: i16, family: &[u8]) -> Vec<u8> {
        let mut bytes = b"OpusHead\x01".to_vec();
        bytes.push(channels);
        bytes.extend_from_slice(&skip.to_le_bytes());
        bytes.extend_from_slice(&44_100_u32.to_le_bytes());
        bytes.extend_from_slice(&gain.to_le_bytes());
        bytes.extend_from_slice(family);
        bytes
    }

    fn read(bytes: &[u8]) -> Result<Song, UnavailableReason> {
        Song::read(bytes, Timestamp::ZERO)
    }

    #[test]
    fn the_header_gives_the_start_and_the_gain() {
        let song = read(&header(2, 312, -1_536, &[0])).unwrap();
        assert_eq!(song.start(), Timestamp::new(312));
        assert!((song.gain - 0.501_187).abs() < 1e-5, "{}", song.gain);
        assert_eq!(read(&header(1, 0, 0, &[0])).unwrap().gain, 1.0);
        assert_eq!(
            read(&header(1, 0, i16::MAX, &[0])).unwrap().gain,
            1.0,
            "128 dB is a broken value"
        );
    }

    #[test]
    fn only_one_mono_or_stereo_stream_is_played() {
        assert!(read(&header(1, 0, 0, &[1, 1, 0, 0])).is_ok());
        assert!(read(&header(2, 0, 0, &[1, 1, 1, 0, 1])).is_ok());
        let refused: [(u8, &[u8]); 8] = [
            (0, &[0]),
            (3, &[0]),
            (6, &[1, 4, 2, 0, 4, 1, 2, 3, 5]),
            // Two mono streams, swapped channels, a silent channel, and a mapping that is cut off.
            (2, &[1, 2, 0, 0, 1]),
            (2, &[1, 1, 1, 1, 0]),
            (2, &[1, 1, 1, 0, 255]),
            (2, &[1, 1, 1, 0]),
            (2, &[1]),
        ];
        for (channels, family) in refused {
            assert_eq!(
                read(&header(channels, 0, 0, family)),
                Err(UnsupportedFormat),
                "{channels} channels, {family:?}"
            );
        }
        let mut whole = header(2, 312, 0, &[0]);
        for (version, plays) in [(0, false), (1, true), (15, true), (16, false)] {
            whole[8] = version;
            assert_eq!(read(&whole).is_ok(), plays, "version {version}");
        }
        whole[8] = 1;
        for length in 0..whole.len() {
            assert_eq!(read(&whole[..length]), Err(UnsupportedFormat));
        }
    }

    #[test]
    fn a_seek_starts_early_but_never_before_the_file() {
        let song = Song::read(&header(2, 312, 0, &[0]), Timestamp::new(1_000)).unwrap();
        for (position_ms, early, target) in [
            (0, 1_000, 1_312),
            (1_000, 1_000, 49_312),
            (10_000, 429_472, 481_312),
        ] {
            let (to, heard) = song.seek(position_ms, 7);
            assert_eq!(heard, Timestamp::new(target));
            let SeekTo::Timestamp { ts, track_id: 7 } = to else {
                panic!("{position_ms} ms: not a timestamp in track 7");
            };
            assert_eq!(ts, Timestamp::new(early));
        }
    }
}
