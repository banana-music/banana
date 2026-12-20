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

    /// One mixed frame of `outgoing` and `incoming` into `into`. `outgoing_scale` brings the outgoing stream to the level
    /// the output will give the incoming one. A channel one side does not have counts as silence.
    pub(crate) fn mix(
        &self,
        done: u64,
        outgoing: Option<&[f32]>,
        outgoing_scale: f32,
        incoming: &[f32],
        into: &mut [f32],
    ) {
        let (out_gain, in_gain) = self.gains(done);
        mix_with(out_gain, in_gain, outgoing, outgoing_scale, incoming, into);
    }
}

/// One frame at explicit levels, for the moment the outgoing stream has run out and the incoming one reaches full level.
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
        assert!((out - 0.7071).abs() < 0.01, "about 3 dB down each: {out}");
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
        fade.mix(0, Some(&[0.5, -0.5]), 2.0, &[0.25, 0.25], &mut mixed);
        let (out, incoming) = fade.gains(0);
        assert!((mixed[0] - (0.5 * 2.0 * out + 0.25 * incoming)).abs() < 1e-6);
        assert!((mixed[1] - (-0.5 * 2.0 * out + 0.25 * incoming)).abs() < 1e-6);
        fade.mix(2, None, 1.0, &[0.25, 0.25], &mut mixed);
        let (_, incoming) = fade.gains(2);
        assert!((mixed[0] - 0.25 * incoming).abs() < 1e-6);
        // A frame that is shorter than the output leaves the extra channel silent on that side.
        mix_with(0.5, 0.5, Some(&[1.0]), 1.0, &[1.0, 1.0], &mut mixed);
        assert_eq!(mixed, [1.0, 0.5]);
    }
}
