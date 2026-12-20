//! The gain curve of a crossfade, kept apart from the decoders and the output so that anything that mixes two streams can
//! use the same curve: the local engine does it here, and a future player for another source can follow it too.
//!
//! The curve is equal power. The outgoing level is the cosine and the incoming level the sine of a quarter turn, so the
//! two levels squared always add up to one and the loudness stays level in the middle of the fade, where plain linear
//! levels would dip by about three decibels.

use std::f32::consts::FRAC_PI_2;

/// A crossfade that lasts a number of output frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fade {
    frames: u64,
}

impl Fade {
    pub(crate) fn new(frames: u64) -> Self {
        Self {
            frames: frames.max(1),
        }
    }

    /// The levels of the outgoing and the incoming stream for frame `done` (counted from zero). They are taken at the middle
    /// of the frame, so the fade never starts or ends on a whole level and a fade of one frame is still half and half.
    pub(crate) fn gains(&self, done: u64) -> (f32, f32) {
        let position = (done.min(self.frames - 1) as f32 + 0.5) / self.frames as f32;
        let (incoming, outgoing) = (position * FRAC_PI_2).sin_cos();
        (outgoing, incoming)
    }
}

/// One mixed frame of `outgoing` and `incoming` into `into`, at the levels `gains` gave, or at levels the caller sets for the
/// moment the outgoing stream has run out and the incoming one reaches full level. `outgoing_scale` brings the outgoing stream
/// to the level the output will give the incoming one. A channel one side does not have counts as silence.
pub(crate) fn mix_with(
    out_gain: f32,
    in_gain: f32,
    outgoing: Option<&[f32]>,
    outgoing_scale: f32,
    incoming: &[f32],
    into: &mut [f32],
) {
    for (channel, slot) in into.iter_mut().enumerate() {
        let out = outgoing.and_then(|frame| frame.get(channel)).copied();
        let heard = incoming.get(channel).copied().unwrap_or(0.0);
        *slot = out.unwrap_or(0.0) * out_gain * outgoing_scale + heard * in_gain;
    }
}

/// The loudness gains of the two songs of a crossfade, kept continuous.
///
/// The output eases its own gain toward the level it is told, so a mix cannot simply switch from the first song's gain to
/// the next one's: the output would still be at the old gain and the first song would jump by the ratio of the two. Instead
/// the output is told one gain that moves from the first song's to the next song's with the fade, and each song is scaled
/// by its own gain over that one, so the first song is heard at its own gain and the next at its own, all along. Each
/// song's gain also eases toward a new value (a measurement that arrives late), the way the output does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Levels {
    first: f32,
    next: f32,
    held: f32,
}

/// What one mixed frame needs: the gain to tell the output, and the scale of each song to go with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Scaled {
    pub(crate) output: f32,
    pub(crate) first: f32,
    pub(crate) next: f32,
}

fn usable(gain: f32) -> f32 {
    if gain.is_finite() && gain > 0.0 {
        gain
    } else {
        1.0
    }
}

impl Levels {
    pub(crate) fn new(first: f32, next: f32) -> Self {
        let (first, next) = (usable(first), usable(next));
        Self {
            first,
            next,
            held: first,
        }
    }

    /// The scales for one frame, `progress` being how far the fade has gone (0 to 1: the incoming level of the fade). A
    /// song's gain moves toward its target by `first_ease` or `next_ease` (0 to 1) each frame.
    pub(crate) fn step(&mut self, targets: (f32, f32), eases: (f32, f32), progress: f32) -> Scaled {
        self.first += (usable(targets.0) - self.first) * eases.0;
        self.next += (usable(targets.1) - self.next) * eases.1;
        let progress = progress.clamp(0.0, 1.0);
        let output = self.first + (self.next - self.first) * progress;
        self.held = output;
        Scaled {
            output,
            first: self.first / output,
            next: self.next / output,
        }
    }

    /// The scales for a frame that keeps the output gain where the last frame left it.
    pub(crate) fn hold(&self) -> Scaled {
        Scaled {
            output: self.held,
            first: self.first / self.held,
            next: self.next / self.held,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_levels_always_carry_the_same_power_and_cross_in_the_middle() {
        let fade = Fade::new(1_000);
        let mut last = (1.0, 0.0);
        for done in 0..1_000 {
            let (out, incoming) = fade.gains(done);
            assert!(
                (out * out + incoming * incoming - 1.0).abs() < 1e-5,
                "{done}"
            );
            assert!(out <= last.0 && incoming >= last.1, "one way only: {done}");
            last = (out, incoming);
        }
        let (out, incoming) = fade.gains(0);
        assert!(
            out > 0.9999 && incoming < 0.002,
            "starts on the outgoing song"
        );
        let (out, incoming) = fade.gains(999);
        assert!(
            out < 0.002 && incoming > 0.9999,
            "ends on the incoming song"
        );
        let (out, incoming) = fade.gains(499);
        assert!((out - incoming).abs() < 0.01, "level in the middle");
        assert!(
            (out - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01,
            "about 3 dB down each: {out}"
        );
    }

    #[test]
    fn a_fade_of_no_frames_or_one_frame_never_divides_by_zero() {
        for frames in [0, 1] {
            let (out, incoming) = Fade::new(frames).gains(0);
            assert!((out - incoming).abs() < 1e-6);
            assert!((out * out + incoming * incoming - 1.0).abs() < 1e-5);
        }
        let (out, incoming) = Fade::new(10).gains(500);
        assert!(
            incoming > 0.99 && out < 0.1,
            "past the end it stays at the end"
        );
    }

    #[test]
    fn mixing_scales_the_outgoing_stream_and_treats_a_missing_one_as_silence() {
        let fade = Fade::new(4);
        let mut mixed = [9.0; 2];
        let (out, incoming) = fade.gains(0);
        mix_with(
            out,
            incoming,
            Some(&[0.5, -0.5]),
            2.0,
            &[0.25, 0.25],
            &mut mixed,
        );
        assert!((mixed[0] - (0.5 * 2.0 * out + 0.25 * incoming)).abs() < 1e-6);
        assert!((mixed[1] - (-0.5 * 2.0 * out + 0.25 * incoming)).abs() < 1e-6);
        let (out, incoming) = fade.gains(2);
        mix_with(out, incoming, None, 1.0, &[0.25, 0.25], &mut mixed);
        assert!((mixed[0] - 0.25 * incoming).abs() < 1e-6);
        // A frame that is shorter than the output leaves the extra channel silent on that side.
        mix_with(0.5, 0.5, Some(&[1.0]), 1.0, &[1.0, 1.0], &mut mixed);
        assert_eq!(mixed, [1.0, 0.5]);
    }

    /// The output eases toward the gain it is told, the way the real one does; each song is heard at that gain times its scale.
    fn heard(
        levels: &mut Levels,
        frames: u32,
        targets: impl Fn(u32) -> (f32, f32),
        ease: f32,
    ) -> Vec<(f32, f32)> {
        let mut output = levels.first;
        (0..frames)
            .map(|frame| {
                let progress = (frame as f32 + 0.5) / frames as f32;
                let scaled = levels.step(targets(frame), (ease, ease), progress);
                output += (scaled.output - output) * 0.01;
                (output * scaled.first, output * scaled.next)
            })
            .collect()
    }

    #[test]
    fn each_song_is_heard_at_its_own_gain_all_through_a_fade_between_different_gains() {
        // A song at 0 dB into one at -9 dB: the gain told to the output moves between the two, and the sound of each does not.
        let mut levels = Levels::new(1.0, 0.355);
        let heard = heard(&mut levels, 48_000, |_| (1.0, 0.355), 0.01);
        let (first, next) = heard.iter().fold((0.0_f32, 0.0_f32), |(a, b), (f, n)| {
            (a.max((f - 1.0).abs()), b.max((n - 0.355).abs()))
        });
        assert!(
            first < 0.01,
            "the first song stays at its own gain: {first}"
        );
        assert!(next < 0.01, "the next song stays at its own gain: {next}");
        // The first song starts at exactly the gain the output already has, so nothing jumps.
        assert!((heard[0].0 - 1.0).abs() < 0.001);
    }

    #[test]
    fn a_gain_that_arrives_in_the_middle_of_the_fade_moves_the_sound_gradually() {
        let mut levels = Levels::new(1.0, 1.0);
        // The next song's measurement arrives a quarter of the way through a four second fade and says it is 9 dB quieter;
        // it eases in over about 400 ms.
        let ease = 1.0 - (-1.0_f32 / (0.4 * 48_000.0)).exp();
        let heard = heard(
            &mut levels,
            192_000,
            |frame| (1.0, if frame < 48_000 { 1.0 } else { 0.355 }),
            ease,
        );
        let step = heard
            .windows(2)
            .map(|pair| {
                (pair[1].1 - pair[0].1)
                    .abs()
                    .max((pair[1].0 - pair[0].0).abs())
            })
            .fold(0.0, f32::max);
        assert!(
            step < 0.0005,
            "the largest change from one frame to the next: {step}"
        );
        assert!((heard[191_999].1 - 0.355).abs() < 0.01, "and it gets there");
        assert!(heard.iter().all(|(f, _)| (f - 1.0).abs() < 0.01));
    }

    #[test]
    fn a_gain_that_is_not_a_number_counts_as_no_change_and_holding_keeps_the_output_gain() {
        let mut levels = Levels::new(f32::NAN, 0.0);
        let scaled = levels.step((f32::INFINITY, -1.0), (0.5, 0.5), 0.5);
        assert_eq!(scaled.output, 1.0);
        assert!(scaled.first.is_finite() && scaled.next.is_finite());
        let mut levels = Levels::new(1.0, 0.5);
        let scaled = levels.step((1.0, 0.5), (0.1, 0.1), 0.5);
        let held = levels.hold();
        assert_eq!(held.output, scaled.output);
        assert!((held.first - scaled.first).abs() < 1e-6);
    }
}
