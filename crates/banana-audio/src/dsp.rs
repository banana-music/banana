//! The sound shaping stages: a ten-band peaking equalizer and a peak limiter.
//!
//! Both run on the output thread in floating point. With the equalizer flat and
//! normalization off the render loop skips them, so the audio passes untouched.

use banana_core::sound::{BAND_HZ, BANDS, Steps};

use crate::output::MAX_CHANNELS;

/// Bandwidth of one octave band: Q of 1.414.
const Q: f64 = std::f64::consts::SQRT_2;
/// One step is half a decibel.
const DB_PER_STEP: f64 = 0.5;
/// A band is left out when its centre sits too near the Nyquist limit to be built.
const MAX_CENTRE_RATIO: f64 = 0.45;
/// The limiter keeps every sample at or under this level, about 0.18 dB below full scale.
pub(crate) const CEILING: f32 = 0.98;
/// Time for the limiter gain to climb back to unity, in seconds.
const RELEASE_SECONDS: f64 = 0.08;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Coefficients {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Coefficients {
    /// A peaking filter (RBJ cookbook) at `centre` hertz with `gain_db` at its centre.
    pub(crate) fn peaking(rate: f64, centre: f64, gain_db: f64) -> Self {
        let amplitude = 10.0_f64.powf(gain_db / 40.0);
        let omega = std::f64::consts::TAU * centre / rate;
        let alpha = omega.sin() / (2.0 * Q);
        let cosine = omega.cos();
        let a0 = 1.0 + alpha / amplitude;
        Self {
            b0: (1.0 + alpha * amplitude) / a0,
            b1: -2.0 * cosine / a0,
            b2: (1.0 - alpha * amplitude) / a0,
            a1: -2.0 * cosine / a0,
            a2: (1.0 - alpha / amplitude) / a0,
        }
    }

    /// Magnitude of the response at `frequency`, as a plain ratio.
    #[cfg(test)]
    pub(crate) fn magnitude(&self, rate: f64, frequency: f64) -> f64 {
        let omega = std::f64::consts::TAU * frequency / rate;
        let (c1, s1) = (omega.cos(), omega.sin());
        let (c2, s2) = ((2.0 * omega).cos(), (2.0 * omega).sin());
        let numerator =
            (self.b0 + self.b1 * c1 + self.b2 * c2).powi(2) + (self.b1 * s1 + self.b2 * s2).powi(2);
        let denominator =
            (1.0 + self.a1 * c1 + self.a2 * c2).powi(2) + (self.a1 * s1 + self.a2 * s2).powi(2);
        (numerator / denominator).sqrt()
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    z1: f64,
    z2: f64,
}

impl State {
    /// Transposed direct form II.
    fn run(&mut self, c: &Coefficients, input: f64) -> f64 {
        let output = c.b0 * input + self.z1;
        self.z1 = c.b1 * input - c.a1 * output + self.z2;
        self.z2 = c.b2 * input - c.a2 * output;
        output
    }
}

#[derive(Clone, Copy)]
struct Band {
    on: bool,
    coefficients: Coefficients,
    states: [State; MAX_CHANNELS],
}

#[derive(Clone)]
pub(crate) struct Equalizer {
    rate: f64,
    steps: Steps,
    preamp: f64,
    /// Fixed storage, so a change of curve never allocates on the audio thread.
    bands: [Band; BANDS],
}

impl Equalizer {
    pub(crate) fn new(rate: u32) -> Self {
        Self {
            rate: f64::from(rate),
            steps: [0; BANDS],
            preamp: 1.0,
            bands: [Band {
                on: false,
                coefficients: Coefficients::peaking(f64::from(rate), 1_000.0, 0.0),
                states: [State::default(); MAX_CHANNELS],
            }; BANDS],
        }
    }

    pub(crate) fn steps(&self) -> Steps {
        self.steps
    }

    /// True when no band changes the sound.
    pub(crate) fn is_flat(&self) -> bool {
        self.bands.iter().all(|band| !band.on)
    }

    /// Sets the curve. A band moves its filter and keeps its state, and a band that returns
    /// to zero drops out. The whole chain is lowered by its largest boost. That headroom covers one band
    /// on its own, so neighbouring boosts can still add up past it, and the limiter catches the rest.
    pub(crate) fn set_steps(&mut self, steps: &Steps) {
        if *steps == self.steps {
            return;
        }
        let mut boost = 0;
        for (index, step) in steps.iter().enumerate() {
            let centre = f64::from(BAND_HZ[index]);
            let band = &mut self.bands[index];
            if *step == 0 || centre >= self.rate * MAX_CENTRE_RATIO {
                band.on = false;
                band.states = [State::default(); MAX_CHANNELS];
                continue;
            }
            band.on = true;
            band.coefficients =
                Coefficients::peaking(self.rate, centre, f64::from(*step) * DB_PER_STEP);
            boost = boost.max(*step);
        }
        self.preamp = 10.0_f64.powf(-f64::from(boost) * DB_PER_STEP / 20.0);
        self.steps = *steps;
    }

    /// Filters one frame in place.
    pub(crate) fn process(&mut self, frame: &mut [f32]) {
        if self.is_flat() {
            return;
        }
        for (channel, sample) in frame.iter_mut().enumerate().take(MAX_CHANNELS) {
            let mut value = f64::from(*sample) * self.preamp;
            for band in self.bands.iter_mut().filter(|band| band.on) {
                value = band.states[channel].run(&band.coefficients, value);
            }
            *sample = value as f32;
        }
    }

    #[cfg(test)]
    pub(crate) fn preamp_db(&self) -> f64 {
        20.0 * self.preamp.log10()
    }
}

/// A peak limiter with instant attack and a smooth release. It lowers the gain just
/// enough that no sample passes the ceiling, and lets it climb back afterwards.
#[derive(Clone)]
pub(crate) struct Limiter {
    gain: f64,
    release: f64,
}

impl Limiter {
    pub(crate) fn new(rate: u32) -> Self {
        Self {
            gain: 1.0,
            release: 1.0 - (-1.0 / (RELEASE_SECONDS * f64::from(rate))).exp(),
        }
    }

    pub(crate) fn process(&mut self, frame: &mut [f32]) {
        let peak = frame
            .iter()
            .fold(0.0_f64, |peak, sample| peak.max(f64::from(sample.abs())));
        let ceiling = f64::from(CEILING);
        let ceiling_gain = if peak > ceiling { ceiling / peak } else { 1.0 };
        let released = self.gain + (1.0 - self.gain) * self.release;
        self.gain = released.min(ceiling_gain);
        // The release curve only nears unity, so settle once the difference cannot be heard.
        if self.gain >= 1.0 || (ceiling_gain == 1.0 && self.gain > 0.9999) {
            self.gain = 1.0;
            return;
        }
        for sample in frame {
            // The product is rounded to f32 and can land one step over; clamp keeps the ceiling exact.
            *sample = (f64::from(*sample) * self.gain).clamp(-ceiling, ceiling) as f32;
        }
    }

    /// Lets go of any gain reduction, for when the stage is bypassed.
    pub(crate) fn reset(&mut self) {
        self.gain = 1.0;
    }

    #[cfg(test)]
    pub(crate) fn gain(&self) -> f64 {
        self.gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.log10()
    }

    #[test]
    fn each_band_gives_exactly_its_gain_at_its_centre() {
        for (band, hz) in BAND_HZ.iter().enumerate() {
            for steps in [12, -12, 24, -24, 1] {
                let gain = f64::from(steps) * DB_PER_STEP;
                let filter = Coefficients::peaking(RATE, f64::from(*hz), gain);
                let measured = db(filter.magnitude(RATE, f64::from(*hz)));
                assert!(
                    (measured - gain).abs() < 0.001,
                    "band {band} ({hz} Hz) at {gain} dB measured {measured} dB"
                );
            }
        }
    }

    #[test]
    fn a_band_is_nearly_flat_far_from_its_centre() {
        let filter = Coefficients::peaking(RATE, 1_000.0, 12.0);
        assert!(db(filter.magnitude(RATE, 31.0)).abs() < 0.3);
        assert!(db(filter.magnitude(RATE, 16_000.0)).abs() < 0.3);
        // The band is one octave wide: half of the boost, in decibels, is left half an octave
        // from the centre, and a small part of it one octave away.
        let half_octave = db(filter.magnitude(RATE, 1_000.0 * 2.0_f64.sqrt()));
        assert!((half_octave - 6.0).abs() < 0.5, "{half_octave}");
        let octave = db(filter.magnitude(RATE, 2_000.0));
        assert!(octave > 1.5 && octave < 4.0, "{octave}");
    }

    #[test]
    fn the_response_holds_at_other_sample_rates() {
        for rate in [44_100.0, 96_000.0, 192_000.0] {
            let filter = Coefficients::peaking(rate, 4_000.0, -6.0);
            assert!(
                (db(filter.magnitude(rate, 4_000.0)) + 6.0).abs() < 0.001,
                "{rate}"
            );
        }
    }

    #[test]
    fn a_flat_curve_builds_no_filters_and_leaves_samples_untouched() {
        let mut eq = Equalizer::new(48_000);
        eq.set_steps(&[0; BANDS]);
        assert!(eq.is_flat());
        let mut frame = [0.25_f32, -0.5];
        eq.process(&mut frame);
        assert_eq!(frame, [0.25, -0.5]);
    }

    #[test]
    fn the_whole_chain_is_lowered_by_the_largest_boost_only() {
        let mut eq = Equalizer::new(48_000);
        eq.set_steps(&[12, 4, 0, 0, 0, 0, 0, 0, -8, 0]);
        assert!((eq.preamp_db() + 6.0).abs() < 1e-9);
        eq.set_steps(&[0, 0, 0, 0, 0, 0, 0, 0, -8, 0]);
        assert!(eq.preamp_db().abs() < 1e-9, "cuts alone need no headroom");
    }

    #[test]
    fn a_sine_at_a_band_centre_is_scaled_by_that_band_gain_and_the_headroom() {
        let mut eq = Equalizer::new(48_000);
        let mut steps = [0; BANDS];
        steps[5] = 12; // +6 dB at 1 kHz
        eq.set_steps(&steps);
        let mut peak = 0.0_f32;
        for n in 0..48_000 {
            let mut frame =
                [(0.25 * (std::f64::consts::TAU * 1_000.0 * f64::from(n) / RATE).sin()) as f32];
            eq.process(&mut frame);
            if n > 24_000 {
                peak = peak.max(frame[0].abs());
            }
        }
        // +6 dB from the band, -6 dB of headroom for it: the level is back where it began.
        assert!((f64::from(peak) - 0.25).abs() < 0.002, "{peak}");
    }

    #[test]
    fn a_cut_and_a_boost_behave_in_the_right_direction() {
        let measure = |band: usize, step: i8| {
            let mut eq = Equalizer::new(48_000);
            let mut steps = [0; BANDS];
            steps[band] = step;
            eq.set_steps(&steps);
            let hz = f64::from(BAND_HZ[band]);
            let mut peak = 0.0_f32;
            for n in 0..96_000 {
                let mut frame =
                    [(0.1 * (std::f64::consts::TAU * hz * f64::from(n) / RATE).sin()) as f32];
                eq.process(&mut frame);
                if n > 48_000 {
                    peak = peak.max(frame[0].abs());
                }
            }
            db(f64::from(peak) / 0.1)
        };
        assert!((measure(3, -12) + 6.0).abs() < 0.1);
        assert!(
            (measure(7, 12) - 0.0).abs() < 0.1,
            "boost minus its own headroom"
        );
    }

    #[test]
    fn a_band_too_near_the_nyquist_limit_is_left_out() {
        let mut eq = Equalizer::new(22_050);
        let mut steps = [0; BANDS];
        steps[9] = 12; // 16 kHz cannot be built at 22.05 kHz
        eq.set_steps(&steps);
        assert!(eq.is_flat());
    }

    #[test]
    fn changing_the_curve_keeps_the_state_of_bands_that_stay() {
        let mut eq = Equalizer::new(48_000);
        let mut steps = [0; BANDS];
        steps[4] = 8;
        eq.set_steps(&steps);
        for n in 0..200 {
            eq.process(&mut [(f64::from(n) * 0.01).sin() as f32]);
        }
        let before = eq.bands[4].states[0].z1;
        assert_ne!(before, 0.0);
        steps[8] = 4;
        eq.set_steps(&steps);
        assert!(eq.bands[4].on && eq.bands[8].on);
        assert_eq!(eq.bands[4].states[0].z1, before);
        assert_eq!(eq.bands[8].states[0].z1, 0.0, "a new band starts clean");
        steps[4] = 0;
        eq.set_steps(&steps);
        assert!(!eq.bands[4].on);
        assert_eq!(
            eq.bands[4].states[0].z1, 0.0,
            "a band that drops out is cleared"
        );
    }

    #[test]
    fn the_limiter_never_lets_a_sample_pass_the_ceiling() {
        let mut limiter = Limiter::new(48_000);
        let mut worst = 0.0_f32;
        for n in 0..48_000 {
            // Loud, ragged input far over full scale.
            let amplitude = 3.0 + (n % 17) as f32 * 0.4;
            let mut frame = [
                amplitude * (n as f32 * 0.37).sin(),
                -amplitude * (n as f32 * 0.11).cos(),
            ];
            limiter.process(&mut frame);
            worst = worst.max(frame[0].abs()).max(frame[1].abs());
        }
        assert!(worst <= CEILING + f32::EPSILON, "{worst}");
    }

    #[test]
    fn the_limiter_is_silent_below_the_ceiling_and_recovers_after_a_peak() {
        let mut limiter = Limiter::new(48_000);
        let mut quiet = [0.5_f32, -0.9];
        limiter.process(&mut quiet);
        assert_eq!(quiet, [0.5, -0.9]);
        limiter.process(&mut [4.0, 0.0]);
        assert!(limiter.gain() < 0.3);
        for _ in 0..48_000 {
            limiter.process(&mut [0.1, 0.1]);
        }
        assert_eq!(limiter.gain(), 1.0);
    }
}
