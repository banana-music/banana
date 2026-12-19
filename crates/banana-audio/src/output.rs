use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};

use banana_core::sound::{BANDS, Loudness, Normalization, SoundSettings};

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
    /// What the output thread last played: the loudness source and fallback flag.
    status: AtomicU8,
}

impl Default for SoundControls {
    fn default() -> Self {
        Self {
            rev: AtomicU32::new(0),
            steps: std::array::from_fn(|_| AtomicI8::new(0)),
            mode: AtomicU8::new(0),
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
        self.rev.fetch_add(1, Ordering::Release);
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

/// The equalizer, the loudness gain and the limiter, run on every frame the listener hears.
/// While the equalizer is flat and normalization is off, a frame passes untouched.
struct Shaper {
    rev: Option<u32>,
    mode: Normalization,
    eq: Equalizer,
    limiter: Limiter,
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
            eq: Equalizer::new(format.rate),
            limiter: Limiter::new(format.rate),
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
        self.rev = Some(rev);
        let mut steps = [0; BANDS];
        for (step, slot) in steps.iter_mut().zip(&controls.steps) {
            *step = slot.load(Ordering::Relaxed);
        }
        self.eq.set_steps(&steps);
        self.mode = controls.mode();
    }

    fn active(&self) -> bool {
        self.mode != Normalization::Off || !self.eq.is_flat() || self.gain != 1.0
    }

    fn process(&mut self, samples: &mut [f32], norm: &Norm, controls: &SoundControls) {
        let status = norm.status();
        if status != self.status {
            self.status = status;
            controls.status.store(status, Ordering::Relaxed);
        }
        if !self.active() {
            self.limiter.reset();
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
        self.eq.process(samples);
        self.limiter.process(samples);
    }
}

#[derive(Default)]
pub(crate) struct Progress {
    pub(crate) submitted: AtomicU64,
    pub(crate) latency_ns: AtomicU64,
}

pub(crate) struct Pipe {
    pub(crate) format: Format,
    pub(crate) ring: Producer<Frame>,
    pub(crate) progress: Arc<Progress>,
}

pub(crate) enum DeviceEvent {
    Open(Pipe),
    Lost,
    Unavailable,
}

struct Render {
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

    fn write<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], latency: Duration) {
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

pub(crate) fn run(
    factory: SinkFactory,
    clock_start: u64,
    controls: Arc<Controls>,
    events: Sender<DeviceEvent>,
) {
    match factory {
        SinkFactory::Null {
            rate,
            channels,
            clock,
        } => {
            if let Some(format) = Format::new(rate, usize::from(channels)) {
                null(format, &clock, clock_start, controls, &events);
            } else {
                let _ = events.send(DeviceEvent::Unavailable);
            }
        }
        SinkFactory::Cpal => cpal_output(controls, &events),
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

fn cpal_output(controls: Arc<Controls>, events: &Sender<DeviceEvent>) {
    let mut opening = open_default(&controls);
    loop {
        if let Ok((stream, pipe, failed)) = opening {
            if events.send(DeviceEvent::Open(pipe)).is_err() {
                return;
            }
            while !failed.load(Ordering::Acquire) {
                if !wait(&controls, IDLE) {
                    return;
                }
            }
            drop(stream);
            if events.send(DeviceEvent::Lost).is_err() {
                return;
            }
        }

        // Each outage gets three retries. A working stream resets the budget.
        opening = Err(());
        for milliseconds in [500, 1_000, 2_000] {
            if !wait(&controls, Duration::from_millis(milliseconds)) {
                return;
            }
            opening = open_default(&controls);
            if opening.is_ok() {
                break;
            }
        }
        if opening.is_err() {
            let _ = events.send(DeviceEvent::Unavailable);
            return;
        }
    }
}

fn wait(controls: &Controls, duration: Duration) -> bool {
    let deadline = Instant::now() + duration;
    while !controls.stop.load(Ordering::Acquire) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        thread::sleep(remaining.min(Duration::from_millis(20)));
    }
    false
}

fn open_default(controls: &Arc<Controls>) -> Result<(Stream, Pipe, Arc<AtomicBool>), ()> {
    let device = cpal::default_host().default_output_device().ok_or(())?;
    let config = device.default_output_config().map_err(|_| ())?;
    let format = Format::new(config.sample_rate(), usize::from(config.channels())).ok_or(())?;
    let sample_format = config.sample_format();
    let config = config.into();
    let (render, pipe) = Render::new(format, controls.clone());
    let failed = Arc::new(AtomicBool::new(false));
    let flag = failed.clone();
    let stream = match sample_format {
        SampleFormat::I8 => build::<i8>(&device, &config, render, flag),
        SampleFormat::I16 => build::<i16>(&device, &config, render, flag),
        SampleFormat::I24 => build::<cpal::I24>(&device, &config, render, flag),
        SampleFormat::I32 => build::<i32>(&device, &config, render, flag),
        SampleFormat::I64 => build::<i64>(&device, &config, render, flag),
        SampleFormat::U8 => build::<u8>(&device, &config, render, flag),
        SampleFormat::U16 => build::<u16>(&device, &config, render, flag),
        SampleFormat::U32 => build::<u32>(&device, &config, render, flag),
        SampleFormat::U64 => build::<u64>(&device, &config, render, flag),
        SampleFormat::F32 => build::<f32>(&device, &config, render, flag),
        SampleFormat::F64 => build::<f64>(&device, &config, render, flag),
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
    fn a_gain_known_at_the_start_of_a_song_is_applied_at_once() {
        let (mut shaper, controls) = track_shaper();
        let gains = run(&mut shaper, &controls, &measured(false), 4_800);
        assert!((gains.last().unwrap() - 2.8).abs() < 0.01);
    }
}
