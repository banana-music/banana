//! Sound shaping for local playback: the ten-band equalizer and loudness normalization.
//!
//! These types are shared by the preference file, the page protocol, the host and the
//! native audio engine, so every layer agrees on the bands, the presets and the limits.

use serde::{Deserialize, Serialize};

/// How loud the listener's volume setting is, as a share of the full amplitude: the cube of the percent, zero when muted.
///
/// Every player takes the setting through this curve, so the same setting sounds equally loud for a song from the PC, Apple
/// Music and SoundCloud. A fade is a second factor on top of it and is not cubed.
pub fn listener_level(percent: u8, muted: bool) -> f32 {
    if muted {
        0.0
    } else {
        (f32::from(percent.min(100)) / 100.0).powi(3)
    }
}

/// Whether two player levels are one and the same: apart by no more than what a player loses by keeping the number at
/// single precision. Relative, because low settings are tiny numbers and none of them may pass for silence.
pub fn same_level(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs())
}

/// The shortest and longest crossfade the listener can choose, in seconds.
pub const CROSSFADE_MIN_SECS: u8 = 1;
pub const CROSSFADE_MAX_SECS: u8 = 12;
/// The length a new install starts with, used once the switch is turned on.
pub const CROSSFADE_DEFAULT_SECS: u8 = 6;

/// Number of equalizer bands.
pub const BANDS: usize = 10;

/// Centre frequency of each band in hertz: the ISO octave series from 31 Hz to 16 kHz.
pub const BAND_HZ: [u32; BANDS] = [31, 62, 125, 250, 500, 1_000, 2_000, 4_000, 8_000, 16_000];

/// One step is half a decibel. A band moves 24 steps either way, so 12 dB.
pub const MAX_STEPS: i8 = 24;

/// Gain steps for the ten bands.
pub type Steps = [i8; BANDS];

/// Brings every step inside the allowed range.
pub fn clamp_steps(steps: Steps) -> Steps {
    steps.map(|step| step.clamp(-MAX_STEPS, MAX_STEPS))
}

/// True when every step is inside the allowed range.
pub fn steps_in_range(steps: &Steps) -> bool {
    steps
        .iter()
        .all(|step| (-MAX_STEPS..=MAX_STEPS).contains(step))
}

/// The named equalizer curves. `Custom` is the curve the listener drew themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqPreset {
    #[default]
    Flat,
    Rock,
    Pop,
    Jazz,
    Classical,
    BassBoost,
    TrebleBoost,
    Vocal,
    Custom,
}

impl EqPreset {
    /// Every preset, in the order the page lists them.
    pub const ALL: [Self; 9] = [
        Self::Flat,
        Self::Rock,
        Self::Pop,
        Self::Jazz,
        Self::Classical,
        Self::BassBoost,
        Self::TrebleBoost,
        Self::Vocal,
        Self::Custom,
    ];

    /// The curve of a named preset, in half decibels. `Custom` has none of its own.
    pub fn steps(self) -> Option<Steps> {
        Some(match self {
            Self::Flat => [0; BANDS],
            Self::Rock => [9, 7, 5, 2, -1, -2, 1, 5, 7, 8],
            Self::Pop => [-2, 3, 6, 7, 5, 0, -2, -3, -3, -3],
            Self::Jazz => [6, 5, 2, 4, -3, -3, 0, 2, 5, 6],
            Self::Classical => [0, 0, 0, 0, 0, 0, -6, -6, -6, -8],
            Self::BassBoost => [12, 10, 8, 5, 2, 0, 0, 0, 0, 0],
            Self::TrebleBoost => [0, 0, 0, 0, 0, 1, 4, 8, 10, 12],
            Self::Vocal => [-4, -4, -2, 2, 6, 7, 6, 3, 0, -2],
            Self::Custom => return None,
        })
    }
}

/// Loudness normalization for local files. Track evens out songs, album keeps the
/// differences inside an album.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Normalization {
    #[default]
    Off,
    Track,
    Album,
}

/// Whether the equalizer also changes Apple Music songs. Apple's agreement does not let apps change its music, so the
/// listener is asked once, the first time it would.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppleEqualizer {
    /// Not asked yet: Apple Music songs play as they are.
    #[default]
    Ask,
    On,
    Off,
}

/// What the listener chose for the sound: the equalizer, normalization and crossfade.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SoundSettings {
    pub eq_on: bool,
    pub preset: EqPreset,
    /// The saved Custom curve. Kept while a named preset is selected.
    pub custom: Steps,
    /// The equalizer for Apple Music songs. The curve is the same one.
    pub apple_eq: AppleEqualizer,
    pub normalization: Normalization,
    /// Fade the end of a local song into the next one. Off means the songs follow each other without a gap.
    pub crossfade: bool,
    /// How long the fade lasts, from `CROSSFADE_MIN_SECS` to `CROSSFADE_MAX_SECS`.
    pub crossfade_secs: u8,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            eq_on: false,
            preset: EqPreset::Flat,
            custom: [0; BANDS],
            apple_eq: AppleEqualizer::Ask,
            normalization: Normalization::Off,
            crossfade: false,
            crossfade_secs: CROSSFADE_DEFAULT_SECS,
        }
    }
}

impl SoundSettings {
    /// The fade the engine applies, in milliseconds: zero while crossfade is off.
    pub fn crossfade_ms(&self) -> u32 {
        if self.crossfade {
            u32::from(
                self.crossfade_secs
                    .clamp(CROSSFADE_MIN_SECS, CROSSFADE_MAX_SECS),
            ) * 1000
        } else {
            0
        }
    }

    /// The curve of the selected preset.
    pub fn curve(&self) -> Steps {
        self.preset
            .steps()
            .unwrap_or_else(|| clamp_steps(self.custom))
    }

    /// The curve the filters use: flat when the equalizer is off.
    pub fn applied(&self) -> Steps {
        if self.eq_on { self.curve() } else { [0; BANDS] }
    }

    /// The curve Apple Music songs get: flat until the listener said yes to it.
    pub fn applied_to_apple(&self) -> Steps {
        if self.apple_eq == AppleEqualizer::On {
            self.applied()
        } else {
            [0; BANDS]
        }
    }

    /// Brings stored values back inside their limits.
    pub fn sanitized(mut self) -> Self {
        self.custom = clamp_steps(self.custom);
        self.crossfade_secs = self
            .crossfade_secs
            .clamp(CROSSFADE_MIN_SECS, CROSSFADE_MAX_SECS);
        self
    }
}

/// The rate the output stream is opened at for local files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SampleRateChoice {
    /// Each file's own rate, when the device takes it. Otherwise the device's own rate, and Banana resamples.
    #[default]
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "44100")]
    Hz44100,
    #[serde(rename = "48000")]
    Hz48000,
    #[serde(rename = "96000")]
    Hz96000,
    #[serde(rename = "192000")]
    Hz192000,
}

impl SampleRateChoice {
    /// The fixed rate, or None for the file's own rate.
    pub fn fixed(self) -> Option<u32> {
        match self {
            Self::Source => None,
            Self::Hz44100 => Some(44_100),
            Self::Hz48000 => Some(48_000),
            Self::Hz96000 => Some(96_000),
            Self::Hz192000 => Some(192_000),
        }
    }
}

/// The sample format of an exclusive-mode stream. Shared mode always goes through the Windows mixer, which works in
/// floating point, so there this choice does nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BitDepthChoice {
    /// The smallest integer format that carries every bit of the file, or a wider one when the device takes no other.
    #[default]
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "16")]
    Bits16,
    #[serde(rename = "24")]
    Bits24,
    #[serde(rename = "32f")]
    Float32,
}

/// How carefully Banana converts a file to another sample rate. Better costs more processor time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResamplerQuality {
    Fast,
    /// What Banana used before the choice existed.
    #[default]
    Balanced,
    Best,
}

/// How local files reach the output device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OutputQuality {
    /// Open the device in WASAPI exclusive mode, so the Windows mixer neither mixes nor converts the sound.
    pub exclusive: bool,
    pub sample_rate: SampleRateChoice,
    pub bit_depth: BitDepthChoice,
    pub resampler: ResamplerQuality,
}

/// The most the Spotify add-on asks Spotify for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpotifyQuality {
    #[serde(rename = "96")]
    Kbps96,
    #[serde(rename = "160")]
    Kbps160,
    #[default]
    #[serde(rename = "320")]
    Kbps320,
}

/// The two qualities Apple's web player has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppleQuality {
    #[serde(rename = "64")]
    Kbps64,
    #[default]
    #[serde(rename = "256")]
    Kbps256,
}

/// How good the songs are that stream, where Banana can say. SoundCloud's player has no such choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StreamQuality {
    /// Ask each service for its highest quality. The choices below are kept, and count while this is off.
    pub highest: bool,
    pub spotify: SpotifyQuality,
    pub apple: AppleQuality,
}

impl Default for StreamQuality {
    fn default() -> Self {
        Self {
            highest: true,
            spotify: SpotifyQuality::default(),
            apple: AppleQuality::default(),
        }
    }
}

impl StreamQuality {
    /// What the Spotify add-on is told, in kbps.
    pub fn spotify_kbps(self) -> u16 {
        match self.spotify {
            _ if self.highest => 320,
            SpotifyQuality::Kbps96 => 96,
            SpotifyQuality::Kbps160 => 160,
            SpotifyQuality::Kbps320 => 320,
        }
    }

    /// What Apple's player is told, in kbps.
    pub fn apple_kbps(self) -> u16 {
        match self.apple {
            _ if self.highest => 256,
            AppleQuality::Kbps64 => 64,
            AppleQuality::Kbps256 => 256,
        }
    }
}

/// Where the loudness of the song playing now comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoudnessSource {
    /// Nothing has played yet.
    #[default]
    Idle,
    /// ReplayGain tags in the file.
    Tags,
    /// An iTunes Sound Check tag in the file.
    SoundCheck,
    /// Banana measured the file itself.
    Measured,
    /// The measurement is still running, so the song plays at its own level for now.
    Measuring,
    /// No tags, and the measurement did not work, so the song plays at its own level.
    Unavailable,
}

/// How loud the local song playing now is, and in five frequency bands from low to high, each from 0 (silent, or
/// 60 dB below full scale) to 255 (full scale). Measured about ten times a second for the fullscreen player's motion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioLevels {
    pub rms: u8,
    pub bands: [u8; 5],
}

/// Loudness state of the song playing now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Loudness {
    pub source: LoudnessSource,
    /// Album mode is chosen, but the file has no album value, so its track value is used.
    pub album_fallback: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_quality_asks_for_the_highest_and_keeps_the_choices() {
        let highest = StreamQuality::default();
        assert_eq!((highest.spotify_kbps(), highest.apple_kbps()), (320, 256));
        let chosen: StreamQuality =
            serde_json::from_str(r#"{"highest":false,"spotify":"96","apple":"64"}"#).unwrap();
        assert_eq!((chosen.spotify_kbps(), chosen.apple_kbps()), (96, 64));
        let again = StreamQuality {
            highest: true,
            ..chosen
        };
        assert_eq!((again.spotify_kbps(), again.apple_kbps()), (320, 256));
        assert_eq!(again.spotify, SpotifyQuality::Kbps96);
    }

    #[test]
    fn the_listeners_volume_is_cubed_and_muted_is_silent() {
        assert_eq!(listener_level(0, false), 0.0);
        assert_eq!(listener_level(25, false), 0.015625);
        assert_eq!(listener_level(50, false), 0.125);
        assert_eq!(listener_level(100, false), 1.0);
        assert_eq!(listener_level(200, false), 1.0);
        assert_eq!(listener_level(80, true), 0.0);
    }

    #[test]
    fn no_low_level_passes_for_silence_or_for_its_neighbour() {
        let level = |percent| f64::from(listener_level(percent, false));
        for percent in 1..=100 {
            assert!(
                !same_level(level(percent), level(percent - 1)),
                "{percent}%"
            );
            // A player that keeps the number at single precision still reports the same level.
            let exact = level(percent) * 0.7;
            assert!(same_level(exact, f64::from(exact as f32)), "{percent}%");
        }
        assert!(same_level(0.0, 0.0));
    }

    #[test]
    fn the_bands_are_the_iso_octaves_in_order() {
        assert_eq!(
            BAND_HZ,
            [31, 62, 125, 250, 500, 1_000, 2_000, 4_000, 8_000, 16_000]
        );
        // Each band is an octave above the one before, within the rounding of the nominal values.
        assert!(BAND_HZ.windows(2).all(|pair| {
            let ratio = f64::from(pair[1]) / f64::from(pair[0]);
            (1.95..=2.05).contains(&ratio)
        }));
    }

    #[test]
    fn every_named_preset_stays_in_range_and_flat_is_zero() {
        for preset in EqPreset::ALL {
            if let Some(steps) = preset.steps() {
                assert!(steps_in_range(&steps), "{preset:?}");
            }
        }
        assert_eq!(EqPreset::Flat.steps(), Some([0; BANDS]));
        assert_eq!(EqPreset::Custom.steps(), None);
    }

    #[test]
    fn presets_are_unique_and_named_on_the_wire() {
        let names: Vec<String> = EqPreset::ALL
            .iter()
            .map(|preset| serde_json::to_string(preset).unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "\"flat\"",
                "\"rock\"",
                "\"pop\"",
                "\"jazz\"",
                "\"classical\"",
                "\"bassBoost\"",
                "\"trebleBoost\"",
                "\"vocal\"",
                "\"custom\""
            ]
        );
        let mut curves: Vec<Steps> = EqPreset::ALL.iter().filter_map(|p| p.steps()).collect();
        let total = curves.len();
        curves.sort();
        curves.dedup();
        assert_eq!(curves.len(), total, "no two presets share a curve");
    }

    #[test]
    fn the_applied_curve_is_flat_when_off_and_follows_the_preset_or_custom_when_on() {
        let mut sound = SoundSettings {
            preset: EqPreset::BassBoost,
            ..SoundSettings::default()
        };
        assert_eq!(sound.applied(), [0; BANDS]);
        sound.eq_on = true;
        assert_eq!(sound.applied(), EqPreset::BassBoost.steps().unwrap());
        sound.preset = EqPreset::Custom;
        sound.custom = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        assert_eq!(sound.applied(), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    }

    #[test]
    fn apple_music_gets_the_curve_only_after_a_yes() {
        let mut sound = SoundSettings {
            eq_on: true,
            preset: EqPreset::BassBoost,
            ..SoundSettings::default()
        };
        assert_eq!(sound.applied_to_apple(), [0; BANDS], "not asked yet");
        sound.apple_eq = AppleEqualizer::Off;
        assert_eq!(sound.applied_to_apple(), [0; BANDS]);
        sound.apple_eq = AppleEqualizer::On;
        assert_eq!(sound.applied_to_apple(), sound.applied());
        sound.eq_on = false;
        assert_eq!(sound.applied_to_apple(), [0; BANDS]);
        // A file saved before the question existed.
        let old: SoundSettings = serde_json::from_str(r#"{"eqOn":true}"#).unwrap();
        assert_eq!(old.apple_eq, AppleEqualizer::Ask);
    }

    #[test]
    fn a_stored_custom_curve_is_clamped() {
        let sound = SoundSettings {
            custom: [100, -100, 0, 25, -25, 24, -24, 1, -1, 0],
            ..SoundSettings::default()
        }
        .sanitized();
        assert_eq!(sound.custom, [24, -24, 0, 24, -24, 24, -24, 1, -1, 0]);
    }

    #[test]
    fn crossfade_is_off_by_default_and_its_length_stays_in_range() {
        let sound = SoundSettings::default();
        assert!(!sound.crossfade);
        assert_eq!(sound.crossfade_ms(), 0, "off means no fade at any length");
        let on = SoundSettings {
            crossfade: true,
            ..sound
        };
        assert_eq!(on.crossfade_ms(), 6_000);
        for (stored, expected) in [(0, 1), (1, 1), (12, 12), (13, 12), (255, 12)] {
            let sound = SoundSettings {
                crossfade: true,
                crossfade_secs: stored,
                ..sound
            }
            .sanitized();
            assert_eq!(sound.crossfade_secs, expected);
            assert_eq!(sound.crossfade_ms(), u32::from(expected) * 1000);
        }
        // A file saved before crossfade existed loads with it off and the default length.
        let old: SoundSettings =
            serde_json::from_str(r#"{"eqOn":true,"normalization":"track"}"#).unwrap();
        assert!(old.eq_on && !old.crossfade);
        assert_eq!(old.crossfade_secs, 6);
    }

    #[test]
    fn the_defaults_change_nothing() {
        let sound = SoundSettings::default();
        assert!(!sound.eq_on);
        assert_eq!(sound.applied(), [0; BANDS]);
        assert_eq!(sound.normalization, Normalization::Off);
    }

    #[test]
    fn output_quality_defaults_to_shared_mode_at_the_source_rate_and_is_named_on_the_wire() {
        let quality = OutputQuality::default();
        assert!(!quality.exclusive);
        assert_eq!(quality.sample_rate, SampleRateChoice::Source);
        assert_eq!(quality.bit_depth, BitDepthChoice::Source);
        // The resampler the engine used before the choice existed.
        assert_eq!(quality.resampler, ResamplerQuality::Balanced);
        assert_eq!(
            serde_json::to_value(quality).unwrap(),
            serde_json::json!({"exclusive": false, "sampleRate": "source", "bitDepth": "source", "resampler": "balanced"})
        );
        let parsed: OutputQuality = serde_json::from_value(
            serde_json::json!({"exclusive": true, "sampleRate": "96000", "bitDepth": "32f"}),
        )
        .unwrap();
        assert_eq!(parsed.sample_rate.fixed(), Some(96_000));
        assert_eq!(parsed.bit_depth, BitDepthChoice::Float32);
        assert_eq!(parsed.resampler, ResamplerQuality::Balanced);
        assert!(
            serde_json::from_value::<OutputQuality>(serde_json::json!({"sampleRate": "22050"}))
                .is_err()
        );
        assert_eq!(SampleRateChoice::Source.fixed(), None);
    }
}
