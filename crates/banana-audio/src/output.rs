use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};

use banana_core::sound::{BANDS, Loudness, Normalization, SoundSettings, Steps};

use crate::dsp::{Equalizer, Limiter};
use crate::loudness::{Norm, loudness_from_status};
use crate::{ManualClock, SinkFactory};

/// Time the loudness gain takes to settle on a new value, in seconds.
const LOUDNESS_RAMP_SECONDS: f64 = 0.01;
/// The same for gains that arrive while their song is already playing, so the level eases over
/// about a second instead of jumping.
const LATE_LOUDNESS_RAMP_SECONDS: f64 = 0.4;
pub(crate) const MAX_CHANNELS: usize = 32;
const IDLE: Duration = Duration::from_millis(2);

#[derive(Clone, Copy)]
pub(crate) struct Format {
    pub(crate) rate: u32,
    pub(crate) channels: usize,
}

impl Format {
    fn new(rate: u32, channels: usize) -> Option<Self> {
        ((8_000..=384_000).contains(&rate) && (1..=MAX_CHANNELS).contains(&channels))
            .then_some(Self { rate, channels })
    }
}

pub(crate) struct Frame {
    pub(crate) generation: u64,
    pub(crate) index: u64,
    /// The loudness gains of the song this frame belongs to.
    norm: Norm,
    samples: [f32; MAX_CHANNELS],
}

impl Frame {
    pub(crate) fn new(generation: u64, index: u64, samples: &[f32], norm: Norm) -> Self {
        let mut frame = Self {
            generation,
            index,
            norm,
            samples: [0.0; MAX_CHANNELS],
        };
        frame.samples[..samples.len()].copy_from_slice(samples);
        frame
    }
}

/// The listener's sound choices, written by the engine handle and read by the output thread.
pub(crate) struct SoundControls {
    /// Counts changes, so the output thread knows when to read the rest again.
    rev: AtomicU32,
    steps: [AtomicI8; BANDS],
    mode: AtomicU8,
    /// The crossfade between two songs in milliseconds, zero while it is off. Read by the decoder thread.
    crossfade_ms: AtomicU32,
    /// What the output thread last played: the loudness source and fallback flag.
    status: AtomicU8,
}

impl Default for SoundControls {
    fn default() -> Self {
        Self {
            rev: AtomicU32::new(0),
            steps: std::array::from_fn(|_| AtomicI8::new(0)),
            mode: AtomicU8::new(0),
            crossfade_ms: AtomicU32::new(0),
            status: AtomicU8::new(0),
        }
    }
}

impl SoundControls {
    pub(crate) fn set(&self, sound: &SoundSettings) {
        for (slot, step) in self.steps.iter().zip(sound.applied()) {
            slot.store(step, Ordering::Relaxed);
        }
        let mode = match sound.normalization {
            Normalization::Off => 0,
            Normalization::Track => 1,
            Normalization::Album => 2,
        };
        self.mode.store(mode, Ordering::Relaxed);
        self.crossfade_ms
            .store(sound.crossfade_ms(), Ordering::Relaxed);
        self.rev.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn crossfade_ms(&self) -> u32 {
        self.crossfade_ms.load(Ordering::Relaxed)
    }

    pub(crate) fn mode(&self) -> Normalization {
        match self.mode.load(Ordering::Relaxed) {
            1 => Normalization::Track,
            2 => Normalization::Album,
            _ => Normalization::Off,
        }
    }

    pub(crate) fn loudness(&self) -> Loudness {
        loudness_from_status(self.status.load(Ordering::Relaxed))
    }
}

pub(crate) struct Controls {
    pub(crate) stop: AtomicBool,
    pub(crate) playing: AtomicBool,
    pub(crate) generation: AtomicU64,
    pub(crate) gain: AtomicU32,
    pub(crate) sound: SoundControls,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            stop: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            gain: AtomicU32::new(1.0_f32.to_bits()),
            sound: SoundControls::default(),
        }
    }
}

/// The share of the distance to a new gain covered by each frame, for a ramp with this time constant.
fn smoothing(seconds: f64, rate: u32) -> f32 {
    (1.0 - (-1.0 / (seconds * f64::from(rate))).exp()) as f32
}

#[derive(Clone)]
struct EqStage {
    eq: Equalizer,
    limiter: Limiter,
}

impl EqStage {
    fn process(&mut self, samples: &mut [f32], normalize: bool) {
        if normalize || !self.eq.is_flat() {
            self.eq.process(samples);
            self.limiter.process(samples);
        } else {
            self.limiter.reset();
        }
    }
}

/// The equalizer, the loudness gain and the limiter, run on every frame the listener hears.
/// While the equalizer is flat and normalization is off, a frame passes untouched.
struct Shaper {
    rev: Option<u32>,
    mode: Normalization,
    stage: EqStage,
    next_stage: Option<EqStage>,
    steps: Steps,
    fade_frames: u32,
    fade_position: u32,
    gain: f32,
    smoothing: f32,
    late_smoothing: f32,
    status: u8,
}

impl Shaper {
    fn new(format: Format) -> Self {
        Self {
            rev: None,
            mode: Normalization::Off,
            stage: EqStage {
                eq: Equalizer::new(format.rate),
                limiter: Limiter::new(format.rate),
            },
            next_stage: None,
            steps: [0; BANDS],
            fade_frames: (format.rate / 50).max(1), // 20 ms
            fade_position: 0,
            gain: 1.0,
            smoothing: smoothing(LOUDNESS_RAMP_SECONDS, format.rate),
            late_smoothing: smoothing(LATE_LOUDNESS_RAMP_SECONDS, format.rate),
            status: 0,
        }
    }

    /// Reads the controls again when they changed.
    fn sync(&mut self, controls: &SoundControls) {
        let rev = controls.rev.load(Ordering::Acquire);
        if self.rev == Some(rev) {
            return;
        }
        for (step, slot) in self.steps.iter_mut().zip(&controls.steps) {
            *step = slot.load(Ordering::Relaxed);
        }
        if self.rev.is_none() {
            self.stage.eq.set_steps(&self.steps);
        }
        self.rev = Some(rev);
        self.mode = controls.mode();
    }

    fn active(&self) -> bool {
        self.mode != Normalization::Off
            || self.next_stage.is_some()
            || !self.stage.eq.is_flat()
            || self.gain != 1.0
    }

    fn process(&mut self, samples: &mut [f32], norm: &Norm, controls: &SoundControls) {
        let status = norm.status();
        if status != self.status {
            self.status = status;
            controls.status.store(status, Ordering::Relaxed);
        }
        // Finish the current fade before applying the latest edit. Restarting from
        // either endpoint in mid-fade would introduce another discontinuity.
        if self.next_stage.is_none() && self.steps != self.stage.eq.steps() {
            let mut next = self.stage.clone();
            next.eq.set_steps(&self.steps);
            if !self.stage.eq.is_flat() || !next.eq.is_flat() {
                self.next_stage = Some(next);
                self.fade_position = 0;
            } else {
                self.stage = next;
            }
        }
        if !self.active() {
            self.stage.limiter.reset();
            return;
        }
        for sample in samples.iter_mut() {
            if !sample.is_finite() {
                *sample = 0.0;
            }
        }
        let target = match self.mode {
            Normalization::Off => 1.0,
            Normalization::Track => norm.track,
            Normalization::Album => norm.album,
        };
        let smoothing = if norm.late {
            self.late_smoothing
        } else {
            self.smoothing
        };
        self.gain += (target - self.gain) * smoothing;
        if (target - self.gain).abs() < 1e-5 {
            self.gain = target;
        }
        if self.gain != 1.0 {
            for sample in samples.iter_mut() {
                *sample *= self.gain;
            }
        }
        let normalize = self.mode != Normalization::Off || self.gain != 1.0;
        if let Some(next) = &mut self.next_stage {
            // Include peak limiting in the crossfade so switching to dry audio
            // cannot remove the limiter from a loud signal in one frame.
            let mut alternate = [0.0; MAX_CHANNELS];
            let alternate = &mut alternate[..samples.len()];
            alternate.copy_from_slice(samples);
            next.process(alternate, normalize);
            self.fade_position += 1;
            if self.fade_position == self.fade_frames {
                samples.copy_from_slice(alternate);
                self.stage = self.next_stage.take().unwrap();
            } else {
                self.stage.process(samples, normalize);
                let mix = self.fade_position as f32 / self.fade_frames as f32;
                for (sample, next) in samples.iter_mut().zip(alternate) {
                    *sample += (*next - *sample) * mix;
                }
            }
        } else {
            self.stage.process(samples, normalize);
        }
    }
}

#[derive(Default)]
pub(crate) struct Progress {
    pub(crate) submitted: AtomicU64,
    pub(crate) latency_ns: AtomicU64,
    // Zero means the stream has no gain to carry forward yet.
    loudness_gain: AtomicU32,
}

pub(crate) struct Pipe {
    pub(crate) format: Format,
    pub(crate) ring: Producer<Frame>,
    pub(crate) progress: Arc<Progress>,
}

impl Pipe {
    pub(crate) fn carry_loudness_gain(&self, previous: &Self) {
        self.progress.loudness_gain.store(
            previous.progress.loudness_gain.load(Ordering::Relaxed),
            Ordering::Relaxed,
        );
    }
}

pub(crate) enum DeviceEvent {
    Open(Pipe),
    Unavailable,
}

pub(crate) struct Render {
    consumer: Consumer<Frame>,
    controls: Arc<Controls>,
    progress: Arc<Progress>,
    format: Format,
    gain: f32,
    target_gain: f32,
    gain_step: f32,
    ramp_left: u32,
    shaper: Shaper,
}

impl Render {
    fn new(format: Format, controls: Arc<Controls>) -> (Self, Pipe) {
        let (ring, consumer) = RingBuffer::new((format.rate / 4) as usize);
        let progress = Arc::new(Progress::default());
        let gain = f32::from_bits(controls.gain.load(Ordering::Relaxed));
        let render = Self {
            consumer,
            controls,
            progress: progress.clone(),
            format,
            gain,
            target_gain: gain,
            gain_step: 0.0,
            ramp_left: 0,
            shaper: Shaper::new(format),
        };
        (
            render,
            Pipe {
                format,
                ring,
                progress,
            },
        )
    }

    pub(crate) fn write<T: SizedSample + FromSample<f32>>(
        &mut self,
        data: &mut [T],
        latency: Duration,
    ) {
        let generation = self.controls.generation.load(Ordering::Acquire);
        let playing = self.controls.playing.load(Ordering::Acquire);
        self.update_gain_target();
        self.shaper.sync(&self.controls.sound);

        // Discard old writes even during pause, so a seek can refill the ring.
        while self
            .consumer
            .peek()
            .is_ok_and(|frame| frame.generation < generation)
        {
            let _ = self.consumer.pop();
        }

        let mut last = None;
        for (offset, output) in data.chunks_mut(self.format.channels).enumerate() {
            let frame = if playing
                && self.controls.playing.load(Ordering::Acquire)
                && self.controls.generation.load(Ordering::Acquire) == generation
                && self
                    .consumer
                    .peek()
                    .is_ok_and(|f| f.generation == generation)
            {
                self.consumer.pop().ok()
            } else {
                None
            };
            if let Some(frame) = &frame {
                if last.is_none() && self.progress.submitted.load(Ordering::Relaxed) == 0 {
                    let seed = self.progress.loudness_gain.load(Ordering::Relaxed);
                    if seed != 0 {
                        self.shaper.gain = f32::from_bits(seed);
                    }
                }
                last = Some((frame.index, offset + 1));
            }
            let gain = self.next_gain();
            let mut shaped = frame.as_ref().map(|frame| frame.samples);
            if let (Some(frame), Some(samples)) = (&frame, shaped.as_mut()) {
                self.shaper.process(
                    &mut samples[..self.format.channels],
                    &frame.norm,
                    &self.controls.sound,
                );
            }
            for (channel, sample) in output.iter_mut().enumerate() {
                let value = shaped
                    .as_ref()
                    .map_or(0.0, |samples| samples[channel] * gain);
                *sample = T::from_sample(if value.is_finite() {
                    value.clamp(-1.0, 1.0)
                } else {
                    0.0
                });
            }
        }

        if let Some((index, frames)) = last {
            self.progress
                .loudness_gain
                .store(self.shaper.gain.to_bits(), Ordering::Relaxed);
            let latency = if latency.is_zero() {
                // The manual clock presents its block immediately.
                0
            } else {
                latency.as_nanos().min(1_000_000_000) as u64
                    + frames as u64 * 1_000_000_000 / u64::from(self.format.rate)
            };
            self.progress.latency_ns.store(latency, Ordering::Relaxed);
            self.progress.submitted.store(index, Ordering::Release);
        }
    }

    fn update_gain_target(&mut self) {
        let target = f32::from_bits(self.controls.gain.load(Ordering::Relaxed));
        if target != self.target_gain {
            self.target_gain = target;
            self.ramp_left = self.format.rate / 100;
            self.gain_step = (target - self.gain) / self.ramp_left as f32;
        }
    }

    fn next_gain(&mut self) -> f32 {
        if self.ramp_left > 0 {
            self.ramp_left -= 1;
            self.gain += self.gain_step;
        }
        if self.ramp_left == 0 {
            self.gain = self.target_gain;
        }
        self.gain
    }
}

pub(crate) fn run_null(
    factory: SinkFactory,
    epoch: u64,
    controls: Arc<Controls>,
    events: Sender<DeviceEvent>,
) {
    if let SinkFactory::Null {
        rate,
        channels,
        clock,
    } = factory
    {
        if let Some(format) = Format::new(rate, usize::from(channels)) {
            null(format, &clock, epoch, controls, &events);
        } else {
            let _ = events.send(DeviceEvent::Unavailable);
        }
    }
}

fn null(
    format: Format,
    clock: &ManualClock,
    epoch: u64,
    controls: Arc<Controls>,
    events: &Sender<DeviceEvent>,
) {
    let (mut render, pipe) = Render::new(format, controls.clone());
    if events.send(DeviceEvent::Open(pipe)).is_err() {
        return;
    }
    let mut rendered = 0;
    let mut scratch = vec![0.0_f32; format.channels * 128];
    while !controls.stop.load(Ordering::Acquire) {
        let elapsed = clock.nanos.load(Ordering::Acquire).saturating_sub(epoch);
        let target = (u128::from(elapsed) * u128::from(format.rate) / 1_000_000_000) as u64;
        let frames = target.saturating_sub(rendered).min(128) as usize;
        // Empty writes still purge an invalidated generation.
        let block = &mut scratch[..frames * format.channels];
        render.write(block, Duration::ZERO);
        if frames == 0 {
            thread::sleep(IDLE);
        } else {
            rendered += frames as u64;
            #[cfg(test)]
            clock.record(block, rendered);
        }
    }
}

pub(crate) fn devices() -> Vec<banana_playback::OutputDevice> {
    let host = cpal::default_host();
    let default = host
        .default_output_device()
        .and_then(|device| device.id().ok());
    host.output_devices()
        .into_iter()
        .flatten()
        .filter_map(|device| {
            let id = device.id().ok()?;
            let name = device.description().ok()?;
            let system_default = default.as_ref() == Some(&id);
            let id = id.to_string();
            (id.len() <= 512 && !id.chars().any(char::is_control)).then(|| {
                banana_playback::OutputDevice {
                    id,
                    name: name.name().chars().take(120).collect(),
                    system_default,
                }
            })
        })
        .take(32)
        .collect()
}

pub(crate) struct LiveStream {
    _stream: Option<Stream>,
    failed: Arc<AtomicBool>,
    pub(crate) fallback: bool,
}

impl LiveStream {
    #[cfg(test)]
    pub(crate) fn fake(rate: u32, controls: &Arc<Controls>) -> (Self, Pipe, Render) {
        let (render, pipe) = Render::new(Format::new(rate, 1).unwrap(), controls.clone());
        let stream = Self {
            _stream: None,
            failed: Arc::new(AtomicBool::new(false)),
            fallback: false,
        };
        (stream, pipe, render)
    }

    pub(crate) fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
}

fn prefer<T>(
    preferred: Option<&str>,
    mut open: impl FnMut(Option<&str>) -> Option<T>,
) -> Option<(T, bool)> {
    if let Some(id) = preferred
        && let Some(output) = open(Some(id))
    {
        return Some((output, false));
    }
    open(None).map(|output| (output, preferred.is_some()))
}

pub(crate) fn open_output(
    selected: Option<&str>,
    allow_fallback: bool,
    rate: u32,
    controls: &Arc<Controls>,
) -> Option<(LiveStream, Pipe)> {
    let host = cpal::default_host();
    let open = |id: Option<&str>| {
        let device = match id {
            Some(id) => host.device_by_id(&id.parse().ok()?)?,
            None => host.default_output_device()?,
        };
        let default = device.default_output_config().ok()?;
        if default.sample_rate() == rate
            && let Ok(opened) = open_stream(&device, default, controls)
        {
            return Some(opened);
        }
        let supported = device.supported_output_configs().into_iter().flatten();
        for config in matching_configs(&default, supported, rate) {
            if let Ok(opened) = open_stream(&device, config, controls) {
                return Some(opened);
            }
        }
        open_stream(&device, default, controls).ok()
    };
    let ((stream, pipe, failed), fallback) = if allow_fallback {
        prefer(selected, open)
    } else {
        open(selected).map(|output| (output, false))
    }?;
    Some((
        LiveStream {
            _stream: Some(stream),
            failed,
            fallback,
        },
        pipe,
    ))
}

fn matching_configs(
    default: &cpal::SupportedStreamConfig,
    supported: impl Iterator<Item = cpal::SupportedStreamConfigRange>,
    rate: u32,
) -> Vec<cpal::SupportedStreamConfig> {
    let mut configs: Vec<_> = supported
        .filter_map(|range| range.try_with_sample_rate(rate))
        // Matching the rate should not cost channels compared with the default.
        .filter(|config| {
            config.channels() >= default.channels()
                && Format::new(rate, usize::from(config.channels())).is_some()
        })
        .collect();
    configs.sort_by_key(|config| {
        (
            config.channels() != default.channels(),
            config.channels().abs_diff(default.channels()),
            config.sample_format() != default.sample_format(),
        )
    });
    configs
}

fn open_stream(
    device: &Device,
    config: cpal::SupportedStreamConfig,
    controls: &Arc<Controls>,
) -> Result<(Stream, Pipe, Arc<AtomicBool>), ()> {
    let format = Format::new(config.sample_rate(), usize::from(config.channels())).ok_or(())?;
    let sample_format = config.sample_format();
    let config = config.into();
    let (render, pipe) = Render::new(format, controls.clone());
    let failed = Arc::new(AtomicBool::new(false));
    let flag = failed.clone();
    let stream = match sample_format {
        SampleFormat::I8 => build::<i8>(device, &config, render, flag),
        SampleFormat::I16 => build::<i16>(device, &config, render, flag),
        SampleFormat::I24 => build::<cpal::I24>(device, &config, render, flag),
        SampleFormat::I32 => build::<i32>(device, &config, render, flag),
        SampleFormat::I64 => build::<i64>(device, &config, render, flag),
        SampleFormat::U8 => build::<u8>(device, &config, render, flag),
        SampleFormat::U16 => build::<u16>(device, &config, render, flag),
        SampleFormat::U32 => build::<u32>(device, &config, render, flag),
        SampleFormat::U64 => build::<u64>(device, &config, render, flag),
        SampleFormat::F32 => build::<f32>(device, &config, render, flag),
        SampleFormat::F64 => build::<f64>(device, &config, render, flag),
        _ => return Err(()),
    }
    .map_err(|_| ())?;
    stream.play().map_err(|_| ())?;
    Ok((stream, pipe, failed))
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: &StreamConfig,
    mut render: Render,
    failed: Arc<AtomicBool>,
) -> Result<Stream, cpal::Error> {
    device.build_output_stream(
        *config,
        move |samples: &mut [T], info| {
            let stamp = info.timestamp();
            let estimate = stamp.playback.duration_since(stamp.callback);
            // Use one millisecond when the driver does not supply a lead time.
            render.write(samples, estimate.max(Duration::from_millis(1)));
        },
        move |error| {
            if !matches!(
                error.kind(),
                cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied
            ) {
                failed.store(true, Ordering::Release);
            }
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpal::{SupportedBufferSize, SupportedStreamConfig, SupportedStreamConfigRange};

    #[test]
    fn preferred_device_is_used_and_default_is_only_a_fallback() {
        let mut attempts = Vec::new();
        let selected = prefer(Some("headphones"), |id| {
            attempts.push(id.map(str::to_owned));
            Some("headphones")
        });
        assert_eq!(selected, Some(("headphones", false)));
        assert_eq!(attempts, [Some("headphones".into())]);

        let fallback = prefer(Some("unplugged"), |id| id.is_none().then_some("speakers"));
        assert_eq!(fallback, Some(("speakers", true)));
        assert_eq!(
            prefer(None, |_| Some("speakers")),
            Some(("speakers", false))
        );
        assert_eq!(prefer::<()>(Some("unplugged"), |_| None), None);
    }

    #[test]
    fn source_rate_can_use_another_format_before_resampling() {
        let default =
            SupportedStreamConfig::new(2, 48_000, SupportedBufferSize::Unknown, SampleFormat::I16);
        let supported = [
            SupportedStreamConfigRange::new(
                2,
                48_000,
                48_000,
                SupportedBufferSize::Unknown,
                SampleFormat::I16,
            ),
            SupportedStreamConfigRange::new(
                1,
                44_100,
                96_000,
                SupportedBufferSize::Unknown,
                SampleFormat::I16,
            ),
            SupportedStreamConfigRange::new(
                2,
                44_100,
                96_000,
                SupportedBufferSize::Unknown,
                SampleFormat::F32,
            ),
        ];
        let matched = matching_configs(&default, supported.into_iter(), 44_100);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].sample_rate(), 44_100);
        assert_eq!(matched[0].channels(), 2);
        assert_eq!(matched[0].sample_format(), SampleFormat::F32);
        assert!(matching_configs(&default, supported.into_iter(), 192_000).is_empty());
    }

    use banana_core::sound::LoudnessSource;

    fn track_shaper() -> (Shaper, SoundControls) {
        let controls = SoundControls::default();
        controls.set(&SoundSettings {
            normalization: Normalization::Track,
            ..SoundSettings::default()
        });
        let mut shaper = Shaper::new(Format {
            rate: 48_000,
            channels: 2,
        });
        shaper.sync(&controls);
        (shaper, controls)
    }

    /// Plays `frames` frames of a constant 0.05 and returns the gain after each one.
    fn run(shaper: &mut Shaper, controls: &SoundControls, norm: &Norm, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|_| {
                let mut frame = [0.05_f32, 0.05];
                shaper.process(&mut frame, norm, controls);
                shaper.gain
            })
            .collect()
    }

    fn measured(late: bool) -> Norm {
        Norm {
            track: 2.8,
            album: 2.8,
            source: LoudnessSource::Measured,
            album_fallback: true,
            late,
        }
    }

    #[test]
    fn changing_and_disabling_eq_ramps_before_exact_bypass() {
        let controls = SoundControls::default();
        let mut shaper = Shaper::new(Format {
            rate: 48_000,
            channels: 2,
        });
        shaper.sync(&controls);
        let mut previous = [1.0_f32, 0.5];
        for (step, frames) in [(12, 400), (24, 4_800), (0, 4_800)] {
            let mut custom = [0; BANDS];
            custom[0] = step;
            controls.set(&SoundSettings {
                eq_on: step != 0,
                preset: banana_core::sound::EqPreset::Custom,
                custom,
                ..SoundSettings::default()
            });
            shaper.sync(&controls);
            for _ in 0..frames {
                let mut frame = [1.0, 0.5];
                shaper.process(&mut frame, &Norm::UNITY, &controls);
                for (sample, last) in frame.into_iter().zip(previous) {
                    assert!((sample - last).abs() < 0.01, "{last} -> {sample}");
                }
                previous = frame;
            }
            if step == 24 {
                assert!(
                    previous[0] < 0.4,
                    "latest curve did not settle: {previous:?}"
                );
            }
        }
        assert!(!shaper.active());
        let mut frame = [1.0, -0.0_f32];
        shaper.process(&mut frame, &Norm::UNITY, &controls);
        assert_eq!(frame.map(f32::to_bits), [1.0, -0.0_f32].map(f32::to_bits));
    }

    #[test]
    fn a_gain_that_arrives_late_is_eased_in_and_never_jumps() {
        let (mut shaper, controls) = track_shaper();
        let unmeasured = Norm::with_source(LoudnessSource::Measuring);
        run(&mut shaper, &controls, &unmeasured, 4_800);
        assert_eq!(
            shaper.gain, 1.0,
            "a song being measured plays at its own level"
        );
        let gains = run(&mut shaper, &controls, &measured(true), 48_000 * 3);
        let biggest_step = gains
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .fold(0.0_f32, f32::max);
        assert!(biggest_step < 0.001, "{biggest_step}");
        assert!(gains[480] < 1.1, "a tenth of a second in: {}", gains[480]);
        assert!(gains.windows(2).all(|pair| pair[1] >= pair[0]));
        assert!((gains.last().unwrap() - 2.8).abs() < 0.01);
    }

    #[test]
    fn a_replacement_stream_continues_the_previous_loudness_gain() {
        let controls = Arc::new(Controls::default());
        controls.sound.set(&SoundSettings {
            normalization: Normalization::Track,
            ..SoundSettings::default()
        });
        controls.playing.store(true, Ordering::Release);
        let (mut old, mut old_pipe) =
            Render::new(Format::new(48_000, 1).unwrap(), controls.clone());
        let (mut new, mut new_pipe) = Render::new(Format::new(44_100, 1).unwrap(), controls);
        let norm = measured(true);
        for index in 1..=4_800 {
            assert!(
                old_pipe
                    .ring
                    .push(Frame::new(0, index, &[0.05], norm))
                    .is_ok()
            );
        }
        let mut before = [0.0_f32; 4_800];
        old.write(&mut before, Duration::ZERO);
        new_pipe.carry_loudness_gain(&old_pipe);
        assert!(
            new_pipe
                .ring
                .push(Frame::new(0, 4_801, &[0.05], norm))
                .is_ok()
        );
        let mut after = [0.0_f32];
        new.write(&mut after, Duration::ZERO);
        assert!((after[0] - before[4_799]).abs() < 0.0001);
    }

    #[test]
    fn a_gain_known_at_the_start_of_a_song_is_applied_at_once() {
        let (mut shaper, controls) = track_shaper();
        let gains = run(&mut shaper, &controls, &measured(false), 4_800);
        assert!((gains.last().unwrap() - 2.8).abs() < 0.01);
    }
}
