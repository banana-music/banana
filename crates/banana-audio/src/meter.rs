//! A light meter of what plays, for the fullscreen player's motion: how loud it is, and in five frequency bands. Frames
//! are measured as they are queued, in blocks of a tenth of a second, and a block counts once the device has played it,
//! so the levels follow what is heard rather than what is decoded ahead. Nothing here touches the sound.

use std::collections::VecDeque;

use banana_core::sound::AudioLevels;

/// Blocks per second of audio.
const BLOCKS_PER_SECOND: u64 = 10;
/// Where the bands meet, in hertz: below 150, 150 to 500, 500 to 2000, 2000 to 6000, and above.
const CROSSOVERS: [f32; 4] = [150.0, 500.0, 2000.0, 6000.0];
/// The quietest level that counts as more than silence, in dB below full scale.
const FLOOR_DB: f64 = -60.0;
/// Blocks kept waiting for the device. A stream holds far fewer; past this the oldest go.
const MAX_WAITING: usize = 64;
/// Marks a packed value as holding levels, so that silence is not mistaken for nothing playing.
const PRESENT: u64 = 1 << 63;

pub(crate) struct Meter {
    rate: u32,
    block: u64,
    /// One-pole low-pass filters at the crossovers.
    alpha: [f32; 4],
    low: [f32; 4],
    frames: u64,
    sum: f64,
    bands: [f64; 5],
    /// Measured blocks and the frame each one ends on, oldest first.
    waiting: VecDeque<(u64, AudioLevels)>,
}

impl Meter {
    pub(crate) fn new(rate: u32) -> Self {
        let rate = rate.max(1);
        let alpha =
            CROSSOVERS.map(|hz| 1.0 - (-2.0 * std::f32::consts::PI * hz / rate as f32).exp());
        Self {
            rate,
            block: (u64::from(rate) / BLOCKS_PER_SECOND).max(1),
            alpha,
            low: [0.0; 4],
            frames: 0,
            sum: 0.0,
            bands: [0.0; 5],
            waiting: VecDeque::new(),
        }
    }

    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }

    /// Measures one frame (all its channels), the one that ends at frame `written` of the stream.
    pub(crate) fn push(&mut self, frame: &[f32], written: u64) {
        if frame.is_empty() {
            return;
        }
        let x = frame.iter().sum::<f32>() / frame.len() as f32;
        let x = if x.is_finite() { x } else { 0.0 };
        self.sum += f64::from(x * x);
        let mut below = 0.0;
        for (k, low) in self.low.iter_mut().enumerate() {
            *low += self.alpha[k] * (x - *low);
            let band = *low - below;
            self.bands[k] += f64::from(band * band);
            below = *low;
        }
        let high = x - below;
        self.bands[4] += f64::from(high * high);
        self.frames += 1;
        if self.frames >= self.block {
            let frames = self.frames;
            let levels = AudioLevels {
                rms: level(self.sum, frames),
                bands: self.bands.map(|sum| level(sum, frames)),
            };
            self.waiting.push_back((written, levels));
            if self.waiting.len() > MAX_WAITING {
                self.waiting.pop_front();
            }
            self.frames = 0;
            self.sum = 0.0;
            self.bands = [0.0; 5];
        }
    }

    /// The newest block the device has played up to frame `played`, if one finished since the last call.
    pub(crate) fn due(&mut self, played: u64) -> Option<AudioLevels> {
        let mut newest = None;
        while self.waiting.front().is_some_and(|(end, _)| *end <= played) {
            newest = self.waiting.pop_front().map(|(_, levels)| levels);
        }
        newest
    }

    /// Forgets everything queued, as after a seek or a stop.
    pub(crate) fn clear(&mut self) {
        *self = Self::new(self.rate);
    }
}

/// A mean square over `frames` as 0 (at or below the floor) to 255 (full scale).
fn level(sum: f64, frames: u64) -> u8 {
    let rms = (sum / frames.max(1) as f64).sqrt();
    let db = 20.0 * rms.max(1e-9).log10();
    ((db - FLOOR_DB) / -FLOOR_DB * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8
}

/// The levels as one number for an atomic, with [`PRESENT`] set.
pub(crate) fn pack(levels: AudioLevels) -> u64 {
    let mut packed = PRESENT | u64::from(levels.rms);
    for (k, band) in levels.bands.iter().enumerate() {
        packed |= u64::from(*band) << (8 * (k + 1));
    }
    packed
}

pub(crate) fn unpack(packed: u64) -> Option<AudioLevels> {
    if packed & PRESENT == 0 {
        return None;
    }
    let byte = |k: usize| (packed >> (8 * k)) as u8;
    Some(AudioLevels {
        rms: byte(0),
        bands: [byte(1), byte(2), byte(3), byte(4), byte(5)],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(meter: &mut Meter, hz: f32, amplitude: f32, frames: u64, from: u64) {
        let rate = meter.rate() as f32;
        for n in 0..frames {
            let t = (from + n) as f32 / rate;
            let x = amplitude * (2.0 * std::f32::consts::PI * hz * t).sin();
            meter.push(&[x, x], from + n + 1);
        }
    }

    #[test]
    fn a_block_counts_once_the_device_has_played_it() {
        let mut meter = Meter::new(48_000);
        tone(&mut meter, 1_000.0, 0.5, 4_800, 0);
        assert_eq!(meter.due(4_799), None);
        let levels = meter.due(4_800).expect("one block");
        // A sine at half scale is about -9 dB: well up the range, not at the top.
        assert!((200..235).contains(&levels.rms), "{levels:?}");
        assert_eq!(meter.due(10_000), None, "each block once");
    }

    #[test]
    fn the_bands_follow_the_pitch_and_silence_is_zero() {
        let mut meter = Meter::new(48_000);
        tone(&mut meter, 60.0, 0.5, 9_600, 0);
        let bass = meter.due(9_600).expect("bass");
        tone(&mut meter, 9_000.0, 0.5, 9_600, 9_600);
        let treble = meter.due(19_200).expect("treble");
        assert!(bass.bands[0] > bass.bands[4] + 60, "{bass:?}");
        assert!(treble.bands[4] > treble.bands[0] + 60, "{treble:?}");
        let mut quiet = Meter::new(48_000);
        tone(&mut quiet, 440.0, 0.0, 4_800, 0);
        assert_eq!(quiet.due(4_800), Some(AudioLevels::default()));
    }

    #[test]
    fn levels_pack_into_one_number_and_silence_is_not_nothing() {
        let levels = AudioLevels {
            rms: 200,
            bands: [1, 2, 3, 254, 255],
        };
        assert_eq!(unpack(pack(levels)), Some(levels));
        assert_eq!(
            unpack(pack(AudioLevels::default())),
            Some(AudioLevels::default())
        );
        assert_eq!(unpack(0), None);
    }

    #[test]
    fn a_cleared_meter_forgets_what_waits_and_bounds_the_queue() {
        let mut meter = Meter::new(1_000);
        tone(&mut meter, 100.0, 0.5, 100 * 80, 0);
        assert_eq!(meter.waiting.len(), MAX_WAITING);
        meter.clear();
        assert_eq!(meter.due(u64::MAX), None);
    }
}
