//! Turning the engine's floating point samples into the integer or float bytes an exclusive-mode device takes.
//!
//! The decoder turns an n-bit integer sample `s` into `s / 2^(n-1)` (Symphonia's scale). Multiplying by the same power
//! of two and rounding gives `s` back exactly, because every 16- and 24-bit value is exact in an f32. So when nothing
//! changes the samples on the way (no volume below 100 %, no equalizer, no normalization) and the stream is at least as
//! deep as the file, the device receives the file's own samples: bit-perfect.

/// A sample layout in the device buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// The Mac's exclusive mode writes only 16-bit and float samples.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) enum PcmKind {
    I16,
    /// 24 bits in three bytes.
    I24,
    /// 24 bits in the top of a 32-bit word, the low byte zero.
    I24In32,
    I32,
    F32,
}

impl PcmKind {
    #[cfg(any(windows, test))]
    pub(crate) fn of(container_bits: u16, valid_bits: u16, float: bool) -> Option<Self> {
        Some(match (container_bits, valid_bits, float) {
            (16, 16, false) => Self::I16,
            (24, 24, false) => Self::I24,
            (32, 24, false) => Self::I24In32,
            (32, 32, false) => Self::I32,
            (32, 32, true) => Self::F32,
            _ => return None,
        })
    }

    pub(crate) fn bytes(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I24In32 | Self::I32 | Self::F32 => 4,
        }
    }
}

/// Triangular dither of one least significant bit, for 16-bit output of audio that is no longer the file's own samples.
/// It turns the rounding error into a steady, very quiet hiss instead of distortion that follows the music.
#[derive(Debug)]
pub(crate) struct Tpdf(u32);

impl Default for Tpdf {
    fn default() -> Self {
        Self(0x9E37_79B9)
    }
}

impl Tpdf {
    fn uniform(&mut self) -> f32 {
        // xorshift32
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 8) as f32 / (1 << 24) as f32 - 0.5
    }

    fn next(&mut self) -> f32 {
        self.uniform() + self.uniform()
    }
}

fn scaled(sample: f32, full: f64, min: f64, max: f64) -> i64 {
    let value = if sample.is_finite() {
        f64::from(sample) * full
    } else {
        0.0
    };
    value.round().clamp(min, max) as i64
}

/// Writes `samples` into `out` as `kind`, `out` holding exactly `samples.len()` samples of that kind. `dither` is used for
/// 16-bit output only.
pub(crate) fn encode(
    kind: PcmKind,
    samples: &[f32],
    out: &mut [u8],
    mut dither: Option<&mut Tpdf>,
) {
    let width = kind.bytes();
    for (sample, bytes) in samples.iter().zip(out.chunks_exact_mut(width)) {
        match kind {
            PcmKind::I16 => {
                let noise = dither.as_deref_mut().map_or(0.0, Tpdf::next);
                let value = if sample.is_finite() {
                    f64::from(*sample) * 32_768.0 + f64::from(noise)
                } else {
                    0.0
                };
                let value = value.round().clamp(-32_768.0, 32_767.0) as i16;
                bytes.copy_from_slice(&value.to_le_bytes());
            }
            PcmKind::I24 => {
                let value = scaled(*sample, 8_388_608.0, -8_388_608.0, 8_388_607.0) as i32;
                bytes.copy_from_slice(&value.to_le_bytes()[..3]);
            }
            PcmKind::I24In32 => {
                let value = scaled(*sample, 8_388_608.0, -8_388_608.0, 8_388_607.0) as i32;
                bytes.copy_from_slice(&(value << 8).to_le_bytes());
            }
            PcmKind::I32 => {
                let value =
                    scaled(*sample, 2_147_483_648.0, -2_147_483_648.0, 2_147_483_647.0) as i32;
                bytes.copy_from_slice(&value.to_le_bytes());
            }
            PcmKind::F32 => {
                let value = if sample.is_finite() {
                    sample.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                bytes.copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    // A short tail (never expected) is silence rather than old bytes.
    let used = samples.len().min(out.len() / width) * width;
    out[used..].fill(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_16_bit_sample_comes_back_exactly() {
        let samples: Vec<f32> = (i16::MIN..=i16::MAX)
            .map(|s| f32::from(s) / 32_768.0)
            .collect();
        let mut out = vec![0_u8; samples.len() * 2];
        encode(PcmKind::I16, &samples, &mut out, None);
        for (expected, bytes) in (i16::MIN..=i16::MAX).zip(out.chunks_exact(2)) {
            assert_eq!(i16::from_le_bytes([bytes[0], bytes[1]]), expected);
        }
        // In a 24-bit stream a 16-bit sample is the same value, shifted up: still exact.
        let mut wide = vec![0_u8; samples.len() * 4];
        encode(PcmKind::I24In32, &samples, &mut wide, None);
        for (expected, bytes) in (i16::MIN..=i16::MAX).zip(wide.chunks_exact(4)) {
            let word = i32::from_le_bytes(bytes.try_into().unwrap());
            assert_eq!(word, i32::from(expected) << 16);
        }
    }

    #[test]
    fn every_24_bit_sample_comes_back_exactly_packed_and_in_32_bits() {
        // Every 24-bit value would be 16 million samples; a dense stride plus both ends covers the scale.
        let values: Vec<i32> = (-8_388_608..=8_388_607)
            .step_by(251)
            .chain([-8_388_608, -1, 0, 1, 8_388_607])
            .collect();
        let samples: Vec<f32> = values.iter().map(|&s| s as f32 / 8_388_608.0).collect();
        let mut packed = vec![0_u8; samples.len() * 3];
        encode(PcmKind::I24, &samples, &mut packed, None);
        let mut words = vec![0_u8; samples.len() * 4];
        encode(PcmKind::I24In32, &samples, &mut words, None);
        for ((expected, three), four) in values
            .iter()
            .zip(packed.chunks_exact(3))
            .zip(words.chunks_exact(4))
        {
            let unpacked = i32::from_le_bytes([0, three[0], three[1], three[2]]) >> 8;
            assert_eq!(unpacked, *expected);
            assert_eq!(i32::from_le_bytes(four.try_into().unwrap()) >> 8, *expected);
            assert_eq!(four[0], 0);
        }
    }

    #[test]
    fn full_scale_clips_and_bad_samples_are_silent() {
        let mut out = [0_u8; 8];
        encode(PcmKind::I16, &[1.0, -1.0, f32::NAN, 2.0], &mut out, None);
        let values: Vec<i16> = out
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(values, [32_767, -32_768, 0, 32_767]);
        let mut float = [0_u8; 8];
        encode(PcmKind::F32, &[0.25, f32::INFINITY], &mut float, None);
        assert_eq!(f32::from_le_bytes(float[..4].try_into().unwrap()), 0.25);
        assert_eq!(f32::from_le_bytes(float[4..].try_into().unwrap()), 0.0);
    }

    #[test]
    fn dither_stays_within_one_step_and_averages_out() {
        let mut dither = Tpdf::default();
        let samples = vec![1000.0_f32 / 32_768.0; 20_000];
        let mut out = vec![0_u8; samples.len() * 2];
        encode(PcmKind::I16, &samples, &mut out, Some(&mut dither));
        let values: Vec<i16> = out
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert!(values.iter().all(|v| (999..=1001).contains(v)));
        assert!(
            values.iter().any(|&v| v != 1000),
            "dither moves some samples"
        );
        let mean = values.iter().map(|&v| f64::from(v)).sum::<f64>() / values.len() as f64;
        assert!((mean - 1000.0).abs() < 0.05, "{mean}");
        assert_eq!(PcmKind::of(32, 24, false), Some(PcmKind::I24In32));
        assert_eq!(PcmKind::of(32, 32, true), Some(PcmKind::F32));
        assert_eq!(PcmKind::of(8, 8, false), None);
    }
}
