use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};

use banana_core::sound::{
    BANDS, BitDepthChoice, Loudness, Normalization, OutputQuality, SampleRateChoice, SoundSettings,
    Steps,
};
use banana_playback::ExclusiveRefusal;

use crate::dsp::{Equalizer, Limiter};
use crate::loudness::{Norm, loudness_from_status};
#[cfg(any(windows, target_os = "macos", test))]
use crate::pcm::{PcmKind, Tpdf, encode};
use crate::{ManualClock, SinkFactory};

/// Time the loudness gain takes to settle on a new value, in seconds.
const LOUDNESS_RAMP_SECONDS: f64 = 0.01;
/// The same for gains that arrive while their song is already playing, so the level eases over
/// about a second instead of jumping.
const LATE_LOUDNESS_RAMP_SECONDS: f64 = 0.4;
pub(crate) const MAX_CHANNELS: usize = 32;
const IDLE: Duration = Duration::from_millis(2);
/// How long a Mac's device runs on with nothing to play, so a short pause does not switch it off and on.
const REST_AFTER: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
pub(crate) struct Format {
    pub(crate) rate: u32,
    pub(crate) channels: usize,
}

impl Format {
    pub(crate) fn new(rate: u32, channels: usize) -> Option<Self> {
        Self::up_to(384_000, rate, channels)
    }

    /// The layout of a shared stream for a named system: `mac` is true on a Mac. There the stream takes the rate the device
    /// already has (see [`shared_rate`]), and some devices run at up to 768 kHz, faster than any file Banana plays.
    fn shared(mac: bool, rate: u32, channels: usize) -> Option<Self> {
        Self::up_to(if mac { 768_000 } else { 384_000 }, rate, channels)
    }

    fn up_to(highest: u32, rate: u32, channels: usize) -> Option<Self> {
        ((8_000..=highest).contains(&rate) && (1..=MAX_CHANNELS).contains(&channels))
            .then_some(Self { rate, channels })
    }
}

pub(crate) struct Frame {
    pub(crate) generation: u64,
    pub(crate) index: u64,
    /// The loudness gains of the song this frame belongs to.
    norm: Norm,
    /// The samples are a file's own 16-bit (or narrower) values at its own rate, so a 16-bit stream can carry them
    /// exactly. Decided per file by the worker; anything else is dithered when it is rounded to 16 bits.
    exact16: bool,
    samples: [f32; MAX_CHANNELS],
}

impl Frame {
    pub(crate) fn new(generation: u64, index: u64, samples: &[f32], norm: Norm) -> Self {
        let mut frame = Self {
            generation,
            index,
            norm,
            exact16: false,
            samples: [0.0; MAX_CHANNELS],
        };
        frame.samples[..samples.len()].copy_from_slice(samples);
        frame
    }

    /// Marks the frame as a file's own 16-bit samples.
    pub(crate) fn exact16(mut self, exact: bool) -> Self {
        self.exact16 = exact;
        self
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
    /// The share of `gain` a blend with another player's song leaves, 1 outside of one.
    pub(crate) blend: AtomicU32,
    pub(crate) sound: SoundControls,
    /// The levels of what plays now, packed by [`crate::meter::pack`]; 0 while nothing plays.
    pub(crate) levels: AtomicU64,
    /// Where the song is as last heard, kept by the decoder thread (see [`banana_playback::Playhead`]).
    pub(crate) playhead: std::sync::Mutex<Option<banana_playback::Playhead>>,
    #[cfg(target_os = "macos")]
    pub(crate) mac: crate::mac_output::MacControls,
    /// Test only: what the worker last said about how far ahead of the sink it is, so a test that moves the manual clock
    /// can wait for the worker instead of racing it (a worker that falls behind a clock that runs faster than real time
    /// leaves silence in the output).
    #[cfg(test)]
    pub(crate) feed: Feed,
}

/// The worker's report on its queue, once per turn of its loop.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Feed {
    /// Turns of the worker's loop so far.
    pub(crate) turns: AtomicU64,
    /// Frames queued that the sink has not rendered, as of the last turn.
    pub(crate) ahead: AtomicU64,
    /// Nothing more to queue: no song waits and nothing is left of the one that played.
    pub(crate) drained: AtomicBool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            stop: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            gain: AtomicU32::new(1.0_f32.to_bits()),
            blend: AtomicU32::new(1.0_f32.to_bits()),
            sound: SoundControls::default(),
            levels: AtomicU64::new(0),
            playhead: std::sync::Mutex::new(None),
            #[cfg(target_os = "macos")]
            mac: crate::mac_output::MacControls::default(),
            #[cfg(test)]
            feed: Feed::default(),
        }
    }
}

/// The share of the distance to a new gain covered by each frame, for a ramp with this time constant.
fn smoothing(seconds: f64, rate: u32) -> f32 {
    (1.0 - (-1.0 / (seconds * f64::from(rate))).exp()) as f32
}

/// How far the output's loudness gain moves toward a new value in one frame, for a gain that arrived late or not. A mix of
/// two songs eases each song's gain the same way, so the sound of each changes at the speed the output would.
pub(crate) fn loudness_ease(late: bool, rate: u32) -> f32 {
    smoothing(
        if late {
            LATE_LOUDNESS_RAMP_SECONDS
        } else {
            LOUDNESS_RAMP_SECONDS
        },
        rate,
    )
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

pub(crate) struct Progress {
    pub(crate) submitted: AtomicU64,
    pub(crate) latency_ns: AtomicU64,
    /// When the output took the last block, in nanoseconds after `epoch`.
    taken_ns: AtomicU64,
    epoch: Instant,
    // Zero means the stream has no gain to carry forward yet.
    loudness_gain: AtomicU32,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            submitted: AtomicU64::new(0),
            latency_ns: AtomicU64::new(0),
            taken_ns: AtomicU64::new(0),
            epoch: Instant::now(),
            loudness_gain: AtomicU32::new(0),
        }
    }
}

impl Progress {
    /// The last frame the output took and the moment it is heard, the same however late this is asked.
    pub(crate) fn read(&self) -> (u64, Instant) {
        let submitted = self.submitted.load(Ordering::Acquire);
        let after = self.taken_ns.load(Ordering::Relaxed) + self.latency_ns.load(Ordering::Relaxed);
        (submitted, self.epoch + Duration::from_nanos(after))
    }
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
    target_blend: f32,
    gain_step: f32,
    ramp_left: u32,
    shaper: Shaper,
    /// Every frame of the last block was a file's own 16-bit samples (silence counts as exact).
    // Kept up to date on every system, so the audio callback stays the same. Only exclusive mode reads it.
    #[cfg_attr(not(any(windows, target_os = "macos", test)), allow(dead_code))]
    exact16: bool,
    /// The generation the last frame belonged to.
    heard: Option<u64>,
}

impl Render {
    pub(crate) fn new(format: Format, controls: Arc<Controls>) -> (Self, Pipe) {
        let (ring, consumer) = RingBuffer::new((format.rate / 4) as usize);
        let progress = Arc::new(Progress::default());
        let blend = f32::from_bits(controls.blend.load(Ordering::Relaxed));
        let gain = f32::from_bits(controls.gain.load(Ordering::Relaxed)) * blend;
        let render = Self {
            consumer,
            controls,
            progress: progress.clone(),
            format,
            gain,
            target_gain: gain,
            target_blend: blend,
            gain_step: 0.0,
            ramp_left: 0,
            shaper: Shaper::new(format),
            exact16: true,
            heard: None,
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
        let mut exact16 = true;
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
                exact16 &= frame.exact16;
            }
            // Silence and the first frame of a new song need no ramp. A song that a blend moves on to must start silent.
            if frame.is_none() || self.heard != Some(generation) {
                self.gain = self.target_gain;
                self.ramp_left = 0;
                self.heard = frame.as_ref().map(|_| generation);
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
        self.exact16 = exact16;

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
            let taken = self.progress.epoch.elapsed().as_nanos() as u64;
            self.progress.taken_ns.store(taken, Ordering::Relaxed);
            self.progress.latency_ns.store(latency, Ordering::Relaxed);
            self.progress.submitted.store(index, Ordering::Release);
        }
    }

    /// True when the last block left the samples exactly as decoded: full volume with no ramp under way, and the
    /// equalizer and normalization out of the path.
    #[cfg(any(windows, target_os = "macos", test))]
    pub(crate) fn untouched(&self) -> bool {
        self.gain == 1.0 && self.ramp_left == 0 && !self.shaper.active()
    }

    /// True when the last block was untouched and every frame in it was a file's own 16-bit samples: a 16-bit stream
    /// then carries it exactly, and needs no dither.
    #[cfg(any(windows, target_os = "macos", test))]
    pub(crate) fn exact_16_bit(&self) -> bool {
        self.exact16 && self.untouched()
    }

    fn update_gain_target(&mut self) {
        let blend = f32::from_bits(self.controls.blend.load(Ordering::Relaxed));
        let target = f32::from_bits(self.controls.gain.load(Ordering::Relaxed)) * blend;
        if target != self.target_gain {
            self.target_gain = target;
            // The steps of a blend come every 50 ms. A ramp as long as that joins them.
            let steps = if blend == self.target_blend { 100 } else { 20 };
            self.target_blend = blend;
            self.ramp_left = self.format.rate / steps;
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

/// The parts of the listener's output choices that decide which stream is opened. The resampler is not one of them: it
/// works on the decoded samples, before the stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StreamChoice {
    pub(crate) exclusive: bool,
    pub(crate) rate: SampleRateChoice,
    pub(crate) depth: BitDepthChoice,
}

impl From<OutputQuality> for StreamChoice {
    fn from(quality: OutputQuality) -> Self {
        Self {
            exclusive: quality.exclusive,
            rate: quality.sample_rate,
            depth: quality.bit_depth,
        }
    }
}

/// What a stream is opened for: the device, the file it starts with, and the listener's choices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutputRequest {
    pub(crate) device: Option<String>,
    /// The first file's rate; 0 when it was not known.
    pub(crate) source_rate: u32,
    /// The first file's bit depth. Kept only when it decides the stream (exclusive mode matching the source), so a
    /// shared stream is never reopened for a file that differs only in depth.
    pub(crate) source_bits: Option<u16>,
    pub(crate) choice: StreamChoice,
}

impl OutputRequest {
    pub(crate) fn new(
        device: Option<String>,
        source_rate: u32,
        source_bits: Option<u16>,
        choice: StreamChoice,
    ) -> Self {
        let depth_matters = choice.exclusive && choice.depth == BitDepthChoice::Source;
        Self {
            device,
            source_rate,
            source_bits: source_bits.filter(|_| depth_matters),
            choice,
        }
    }

    /// The rate the stream should run at: the fixed choice, or the file's own. A shared stream on a Mac never follows the
    /// file, see [`shared_rate`].
    pub(crate) fn stream_rate(&self) -> u32 {
        self.choice.rate.fixed().unwrap_or(self.source_rate)
    }
}

/// The sample format of an exclusive-mode stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ExclusiveSamples {
    pub(crate) bits: u16,
    pub(crate) float: bool,
}

/// A layout to offer an exclusive-mode device, before the channels are known.
#[cfg(any(windows, target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) rate: u32,
    pub(crate) container_bits: u16,
    pub(crate) valid_bits: u16,
    pub(crate) float: bool,
}

#[cfg(any(windows, target_os = "macos", test))]
const I16: (u16, u16, bool) = (16, 16, false);
#[cfg(any(windows, target_os = "macos", test))]
const I24: (u16, u16, bool) = (24, 24, false);
#[cfg(any(windows, target_os = "macos", test))]
const I24_IN_32: (u16, u16, bool) = (32, 24, false);
#[cfg(any(windows, target_os = "macos", test))]
const I32: (u16, u16, bool) = (32, 32, false);
#[cfg(any(windows, target_os = "macos", test))]
const F32: (u16, u16, bool) = (32, 32, true);

/// The formats to offer an exclusive-mode device, best first. The rate comes first: the wanted rate in every depth, and
/// only then the device's own rate, which means Banana resamples. For the file's own depth the smallest integer format
/// that holds every bit of it leads, then wider ones (still exact), and a narrower one last. A fixed depth leads with
/// itself and falls back the same way, and the path shown to the listener says what was really opened.
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) fn exclusive_candidates(
    wanted_rate: u32,
    device_rate: u32,
    source_bits: Option<u16>,
    depth: BitDepthChoice,
) -> Vec<Candidate> {
    let exact = match source_bits.unwrap_or(24) {
        0..=16 => [I16, I24_IN_32, I24, I32, F32],
        17..=24 => [I24_IN_32, I24, I32, F32, I16],
        _ => [I32, F32, I24_IN_32, I24, I16],
    };
    let lead: &[(u16, u16, bool)] = match depth {
        BitDepthChoice::Source => &[],
        BitDepthChoice::Bits16 => &[I16],
        BitDepthChoice::Bits24 => &[I24_IN_32, I24],
        BitDepthChoice::Float32 => &[F32],
    };
    let mut depths: Vec<(u16, u16, bool)> = Vec::new();
    for layout in lead.iter().chain(exact.iter()) {
        if !depths.contains(layout) {
            depths.push(*layout);
        }
    }
    let mut rates = Vec::new();
    for rate in [wanted_rate, device_rate] {
        if (8_000..=384_000).contains(&rate) && !rates.contains(&rate) {
            rates.push(rate);
        }
    }
    rates
        .into_iter()
        .flat_map(|rate| {
            depths
                .iter()
                .map(move |&(container_bits, valid_bits, float)| Candidate {
                    rate,
                    container_bits,
                    valid_bits,
                    float,
                })
        })
        .collect()
}

/// Whether the device of a stream that has had nothing to play for `idle` (None: since it opened) stops until the next
/// sound. `mac` is true on a Mac. There a running device keeps the computer from going to sleep, even while all it gets is
/// silence. Elsewhere it runs for as long as the stream is open.
pub(crate) fn rests(mac: bool, idle: Option<Duration>) -> bool {
    mac && idle.is_none_or(|idle| idle >= REST_AFTER)
}

/// Test only: the device behind a fake stream. It counts how often it was stopped and started after the stream opened.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct FakeDevice {
    pub(crate) stops: std::sync::atomic::AtomicUsize,
    pub(crate) starts: std::sync::atomic::AtomicUsize,
    pub(crate) runs: AtomicBool,
    /// It answers every stop and start with an error.
    pub(crate) gone: AtomicBool,
    /// Set by the driver of a real device when it fails.
    pub(crate) failed: Arc<AtomicBool>,
}

#[cfg(test)]
impl FakeDevice {
    fn run(&self, run: bool) -> bool {
        let count = if run { &self.starts } else { &self.stops };
        count.fetch_add(1, Ordering::AcqRel);
        let done = !self.gone.load(Ordering::Acquire);
        if done {
            self.runs.store(run, Ordering::Release);
        }
        done
    }
}

#[cfg(test)]
struct Alive(Arc<std::sync::atomic::AtomicUsize>);

#[cfg(test)]
impl Drop for Alive {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) struct LiveStream {
    stream: Option<Stream>,
    #[cfg(windows)]
    _exclusive: Option<banana_win32::exclusive_audio::ExclusiveOutput>,
    /// A stream that Banana opened without cpal, in place of `stream`.
    #[cfg(target_os = "macos")]
    mac: Option<crate::mac_output::MacStream>,
    /// Watches whether another app takes the device of a shared stream.
    #[cfg(target_os = "macos")]
    pub(crate) watch: Option<crate::mac_output::Watch>,
    #[cfg(test)]
    _alive: Option<Alive>,
    #[cfg(test)]
    device: Option<Arc<FakeDevice>>,
    failed: Arc<AtomicBool>,
    /// The device is stopped until the next sound (see [`rests`]).
    resting: bool,
    pub(crate) fallback: bool,
    /// Set when the device was opened in exclusive mode, with what it took.
    pub(crate) exclusive: Option<ExclusiveSamples>,
    /// Exclusive mode was asked for and refused, so this stream is shared.
    pub(crate) refused: Option<ExclusiveRefusal>,
}

impl LiveStream {
    #[cfg(test)]
    pub(crate) fn fake(rate: u32, controls: &Arc<Controls>) -> (Self, Pipe, Render) {
        let format = Format::shared(cfg!(target_os = "macos"), rate, 1).unwrap();
        let (render, pipe) = Render::new(format, controls.clone());
        let stream = Self {
            stream: None,
            #[cfg(windows)]
            _exclusive: None,
            #[cfg(target_os = "macos")]
            mac: None,
            #[cfg(target_os = "macos")]
            watch: None,
            _alive: None,
            device: None,
            failed: Arc::new(AtomicBool::new(false)),
            resting: false,
            fallback: false,
            exclusive: None,
            refused: None,
        };
        (stream, pipe, render)
    }

    /// Counts this stream in `alive` until it is dropped.
    #[cfg(test)]
    pub(crate) fn tracked(mut self, alive: &Arc<std::sync::atomic::AtomicUsize>) -> Self {
        alive.fetch_add(1, Ordering::AcqRel);
        self._alive = Some(Alive(alive.clone()));
        self
    }

    /// Puts this fake stream on `device`.
    #[cfg(test)]
    pub(crate) fn on(mut self, device: &Arc<FakeDevice>) -> Self {
        self.failed = device.failed.clone();
        self.device = Some(device.clone());
        self
    }

    /// Test only: what [`open_on`] does with `rest` for a real stream.
    #[cfg(test)]
    pub(crate) fn opened(mut self, rest: bool) -> Self {
        self.resting = rest;
        if let Some(device) = &self.device {
            device.runs.store(!rest, Ordering::Release);
        }
        self
    }

    pub(crate) fn failed(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.mac.as_ref().is_some_and(|stream| stream.failed())
            // While the device rests nothing is lost, and the first question after that comes at once.
            || (!self.resting && self.watch.as_ref().is_some_and(|watch| watch.taken()))
        {
            return true;
        }
        self.failed.load(Ordering::Acquire)
    }

    /// Stops the device or, with `rest` false, starts it again. What is queued stays queued, because the callback that takes
    /// it runs only while the device does. A device that does not start again counts as failed.
    pub(crate) fn rest(&mut self, rest: bool) {
        if self.resting == rest {
            return;
        }
        self.resting = rest;
        let done = match &self.stream {
            Some(stream) if rest => stream.pause().is_ok(),
            Some(stream) => stream.play().is_ok(),
            #[cfg(target_os = "macos")]
            None if self.mac.is_some() => self.mac.as_mut().is_some_and(|mac| mac.run(!rest)),
            #[cfg(test)]
            None => self.device.as_ref().is_none_or(|device| device.run(!rest)),
            #[cfg(not(test))]
            None => true,
        };
        if !done && !rest {
            self.failed.store(true, Ordering::Release);
        }
    }

    /// A stream that Banana opened without cpal.
    #[cfg(target_os = "macos")]
    fn on_mac(stream: crate::mac_output::MacStream) -> Self {
        Self {
            stream: None,
            mac: Some(stream),
            watch: None,
            #[cfg(test)]
            _alive: None,
            #[cfg(test)]
            device: None,
            failed: Arc::new(AtomicBool::new(false)),
            resting: false,
            fallback: false,
            exclusive: None,
            refused: None,
        }
    }

    pub(crate) fn is_exclusive(&self) -> bool {
        self.exclusive.is_some()
    }

    /// Whether this stream, opened for `active`, can also play a file of `rate` and `bits` without a new stream. In
    /// exclusive mode at the file's own depth a deeper file needs a deeper stream, unless this one was already opened
    /// for a file at least as deep (the device gave what it could).
    pub(crate) fn carries(&self, active: &OutputRequest, rate: u32, bits: Option<u16>) -> bool {
        self.carries_on(cfg!(target_os = "macos"), active, rate, bits)
    }

    /// [`Self::carries`] for a named system: `mac` is true on a Mac.
    fn carries_on(&self, mac: bool, active: &OutputRequest, rate: u32, bits: Option<u16>) -> bool {
        // A fixed stream rate takes every file, and so does a shared stream on a Mac, which never follows the file's rate
        // (see [`shared_rate`]). Otherwise the stream follows it. A stream that is shared only because the device refused
        // exclusive mode does not last for another rate: the device may take that one.
        let takes_every_rate = active.choice.rate.fixed().is_some()
            || (mac && !self.is_exclusive() && self.refused.is_none());
        if !takes_every_rate && active.source_rate != rate {
            return false;
        }
        let Some(samples) = self.exclusive else {
            return true;
        };
        if active.choice.depth != BitDepthChoice::Source {
            return true;
        }
        let exact = if samples.float { 24 } else { samples.bits };
        bits.is_none_or(|bits| {
            bits <= exact || active.source_bits.is_some_and(|opened| opened >= bits)
        })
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

/// Opens the stream `request` asks for, on the selected device or, when `allow_fallback`, on the system default if the
/// selected one cannot be opened. Exclusive mode is tried first when chosen; a refusal falls back to shared mode on the
/// same device and is recorded on the stream. With `rest` a shared device does not start yet (see [`LiveStream::rest`]).
pub(crate) fn open_output(
    request: &OutputRequest,
    allow_fallback: bool,
    rest: bool,
    controls: &Arc<Controls>,
) -> Option<(LiveStream, Pipe)> {
    open_free(request.device.as_deref(), allow_fallback, controls, |id| {
        open_on(id, request, rest, controls)
    })
}

/// [`open_output`] with `open` for one device. On a Mac a device that another app holds for itself is passed over, as if it
/// did not open, and a shared stream watches for an app that takes its device later. Windows does both by itself.
pub(crate) fn open_free(
    preferred: Option<&str>,
    allow_fallback: bool,
    controls: &Controls,
    mut open: impl FnMut(Option<&str>) -> Option<(LiveStream, Pipe)>,
) -> Option<(LiveStream, Pipe)> {
    #[cfg(target_os = "macos")]
    let mut open = |id: Option<&str>| {
        if crate::mac_output::output_busy(&*controls.mac.hal, id) {
            return None;
        }
        let (mut stream, pipe) = open(id)?;
        if !stream.is_exclusive() {
            stream.watch = crate::mac_output::Watch::new(controls, id);
        }
        Some((stream, pipe))
    };
    #[cfg(not(target_os = "macos"))]
    let _ = controls;
    let ((mut stream, pipe), fallback) = if allow_fallback {
        prefer(preferred, open)
    } else {
        open(preferred).map(|output| (output, false))
    }?;
    stream.fallback = fallback;
    Some((stream, pipe))
}

fn open_on(
    id: Option<&str>,
    request: &OutputRequest,
    rest: bool,
    controls: &Arc<Controls>,
) -> Option<(LiveStream, Pipe)> {
    #[cfg(target_os = "macos")]
    crate::mac_output::repair(controls);
    let rate = request.stream_rate();
    let mut refused = None;
    if request.choice.exclusive {
        match exclusive::open(
            id,
            rate,
            request.source_bits,
            request.choice.depth,
            controls,
        ) {
            Ok(opened) => return Some(opened),
            Err(refusal) => refused = Some(refusal),
        }
    }
    // cpal would change the rate of a Mac's device for every app. Banana's own stream leaves it alone.
    #[cfg(target_os = "macos")]
    if let Some(rate) = request.choice.rate.fixed()
        && let Some((stream, pipe)) = crate::mac_output::open_at(id, rate, rest, controls)
    {
        let stream = LiveStream {
            resting: rest,
            refused,
            ..LiveStream::on_mac(stream)
        };
        return Some((stream, pipe));
    }
    let (stream, pipe, failed) = open_shared(id, rate, rest, controls)?;
    Some((
        LiveStream {
            stream: Some(stream),
            #[cfg(windows)]
            _exclusive: None,
            #[cfg(target_os = "macos")]
            mac: None,
            #[cfg(target_os = "macos")]
            watch: None,
            #[cfg(test)]
            _alive: None,
            #[cfg(test)]
            device: None,
            failed,
            resting: rest,
            fallback: false,
            exclusive: None,
            refused,
        },
        pipe,
    ))
}

/// The rate a shared stream is opened at. A Mac's device runs at one rate for every app, and cpal sets that rate to the
/// stream's and never puts it back. So on a Mac a stream from cpal takes the rate the device already has, and Banana
/// resamples. A rate the listener chose goes through `mac_output::open_at` instead.
const fn shared_rate(mac: bool, wanted: u32, device: u32) -> u32 {
    if mac { device } else { wanted }
}

/// Tries the configurations of a shared stream in order until `open` takes one: at the rate from [`shared_rate`], in the
/// device's own configuration when that has it, else in a matching one from `supported`, and at last as the device runs
/// now. `supported` is read only when the first try did not open. A configuration Banana has no [`Format`] for is skipped.
fn open_configured<T>(
    default: cpal::SupportedStreamConfig,
    supported: impl Iterator<Item = cpal::SupportedStreamConfigRange>,
    wanted: u32,
    mut open: impl FnMut(cpal::SupportedStreamConfig, Format) -> Option<T>,
) -> Option<T> {
    let mac = cfg!(target_os = "macos");
    let rate = shared_rate(mac, wanted, default.sample_rate());
    let mut open = |config: cpal::SupportedStreamConfig| {
        let channels = usize::from(config.channels());
        open(config, Format::shared(mac, config.sample_rate(), channels)?)
    };
    if default.sample_rate() == rate
        && let Some(opened) = open(default)
    {
        return Some(opened);
    }
    for config in matching_configs(&default, supported, rate) {
        if let Some(opened) = open(config) {
            return Some(opened);
        }
    }
    open(default)
}

fn open_shared(
    id: Option<&str>,
    rate: u32,
    rest: bool,
    controls: &Arc<Controls>,
) -> Option<(Stream, Pipe, Arc<AtomicBool>)> {
    let host = cpal::default_host();
    let device = match id {
        Some(id) => host.device_by_id(&id.parse().ok()?)?,
        None => host.default_output_device()?,
    };
    let default = device.default_output_config().ok()?;
    // The driver is asked for its list only when the list is read.
    let supported = std::iter::once_with(|| device.supported_output_configs())
        .flatten()
        .flatten();
    open_configured(default, supported, rate, |config, format| {
        open_stream(&device, config, format, rest, controls).ok()
    })
}

/// Whether another app holds the system default output for itself, so that Windows refuses every shared stream on it:
/// cpal reads `AUDCLNT_E_DEVICE_IN_USE` (0x8889000A) as [`cpal::ErrorKind::DeviceBusy`]. The stream tried here is never
/// started and carries no sound. A Mac opens such a stream and says nothing, so there Banana asks who holds the device and
/// opens none.
// Tests set the answer themselves (`test_output_busy`), on a Mac also with made-up devices.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn default_output_busy(controls: &Controls) -> bool {
    #[cfg(target_os = "macos")]
    return crate::mac_output::output_busy(&*controls.mac.hal, None);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = controls;
        default_output_refused()
    }
}

#[cfg(not(target_os = "macos"))]
#[cfg_attr(test, allow(dead_code))]
fn default_output_refused() -> bool {
    let Some(device) = cpal::default_host().default_output_device() else {
        return false;
    };
    let busy = |error: cpal::Error| error.kind() == cpal::ErrorKind::DeviceBusy;
    match device.default_output_config() {
        Ok(config) => device
            .build_output_stream_raw(
                config.config(),
                config.sample_format(),
                |data: &mut cpal::Data, _| data.bytes_mut().fill(0),
                |_| {},
                None,
            )
            .err()
            .is_some_and(busy),
        Err(error) => busy(error),
    }
}

/// Whether another app can play on the device `id` now. A device that another program holds for itself refuses the
/// stream. The stream opened here is dropped at once and carries only silence.
pub(crate) fn takes_shared_stream(id: &str) -> bool {
    takes_shared_stream_on(
        cfg!(target_os = "macos"),
        || held_by_another_app(id),
        || open_shared(Some(id), 0, false, &Arc::new(Controls::default())).is_some(),
    )
}

/// [`takes_shared_stream`] for a named system: `mac` is true on a Mac. There nothing is opened, because a stream switches the
/// device on, even with nothing to play, and because macOS would not refuse it. Banana asks who holds the device instead.
fn takes_shared_stream_on(
    mac: bool,
    held: impl FnOnce() -> bool,
    opens: impl FnOnce() -> bool,
) -> bool {
    if mac { !held() } else { opens() }
}

#[cfg(target_os = "macos")]
fn held_by_another_app(id: &str) -> bool {
    crate::mac_output::output_busy(&crate::mac_output::System, Some(id))
}

/// Only a Mac asks this.
#[cfg(not(target_os = "macos"))]
fn held_by_another_app(_: &str) -> bool {
    false
}

/// Fills an exclusive-mode buffer from `render`, in the device's sample format. Every stream that Banana opens on a Mac
/// without cpal is filled by it too.
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) struct ExclusiveRender {
    render: Render,
    kind: PcmKind,
    scratch: Vec<f32>,
    dither: Tpdf,
}

#[cfg(any(windows, target_os = "macos", test))]
impl ExclusiveRender {
    /// Whether a block is dithered is decided from the frames in it, each marked by the file it came from, so a stream
    /// that outlives one song treats the next one by its own depth.
    pub(crate) fn new(render: Render, kind: PcmKind) -> Self {
        Self {
            render,
            kind,
            scratch: Vec::new(),
            dither: Tpdf::default(),
        }
    }

    pub(crate) fn fill(&mut self, bytes: &mut [u8], latency: Duration) {
        let samples = bytes.len() / self.kind.bytes();
        self.scratch.clear();
        self.scratch.resize(samples, 0.0);
        self.render
            .write(&mut self.scratch, latency.max(Duration::from_millis(1)));
        // A 16-bit stream carries the file's own 16-bit samples untouched; anything else is rounded, so it is dithered.
        let dither = self.kind == PcmKind::I16 && !self.render.exact_16_bit();
        encode(
            self.kind,
            &self.scratch,
            bytes,
            dither.then_some(&mut self.dither),
        );
    }
}

#[cfg(windows)]
mod exclusive {
    use super::*;
    use banana_win32::exclusive_audio::{ExclusiveError, ExclusiveFormat, open_exclusive};
    use std::sync::Mutex;

    /// How long a driver may take to open in exclusive mode before shared mode is used instead.
    const OPEN_TIMEOUT: Duration = Duration::from_secs(5);

    fn refusal(error: ExclusiveError) -> ExclusiveRefusal {
        match error {
            ExclusiveError::NotAllowed => ExclusiveRefusal::NotAllowed,
            ExclusiveError::InUse => ExclusiveRefusal::InUse,
            ExclusiveError::NoFormat => ExclusiveRefusal::NoFormat,
            ExclusiveError::DeviceMissing | ExclusiveError::Failed => ExclusiveRefusal::Failed,
        }
    }

    pub(super) fn open(
        id: Option<&str>,
        rate: u32,
        source_bits: Option<u16>,
        depth: BitDepthChoice,
        controls: &Arc<Controls>,
    ) -> Result<(LiveStream, Pipe), ExclusiveRefusal> {
        // cpal names a WASAPI device "wasapi:<endpoint id>".
        let endpoint = match id {
            Some(id) => Some(
                id.strip_prefix("wasapi:")
                    .ok_or(ExclusiveRefusal::Failed)?
                    .to_owned(),
            ),
            None => None,
        };
        let failed = Arc::new(AtomicBool::new(false));
        let pipe = Arc::new(Mutex::new(None));
        let slot = pipe.clone();
        let controls = controls.clone();
        let output = open_exclusive(
            endpoint,
            move |mix| {
                if usize::from(mix.channels) > MAX_CHANNELS || mix.channels == 0 {
                    return Vec::new();
                }
                exclusive_candidates(rate, mix.rate, source_bits, depth)
                    .into_iter()
                    .map(|candidate| ExclusiveFormat {
                        rate: candidate.rate,
                        channels: mix.channels,
                        channel_mask: mix.channel_mask,
                        container_bits: candidate.container_bits,
                        valid_bits: candidate.valid_bits,
                        float: candidate.float,
                    })
                    .collect()
            },
            move |format| {
                let layout = Format::new(format.rate, usize::from(format.channels));
                let kind = PcmKind::of(format.container_bits, format.valid_bits, format.float);
                let (Some(layout), Some(kind)) = (layout, kind) else {
                    return Box::new(|bytes: &mut [u8], _| bytes.fill(0));
                };
                let (render, opened) = Render::new(layout, controls);
                *slot.lock().unwrap() = Some(opened);
                let mut fill = ExclusiveRender::new(render, kind);
                Box::new(move |bytes: &mut [u8], latency| fill.fill(bytes, latency))
            },
            failed.clone(),
            OPEN_TIMEOUT,
        )
        .map_err(refusal)?;
        let pipe = pipe
            .lock()
            .unwrap()
            .take()
            .ok_or(ExclusiveRefusal::NoFormat)?;
        let format = output.format();
        Ok((
            LiveStream {
                stream: None,
                _exclusive: Some(output),
                #[cfg(test)]
                _alive: None,
                #[cfg(test)]
                device: None,
                failed,
                resting: false,
                fallback: false,
                exclusive: Some(ExclusiveSamples {
                    bits: format.valid_bits,
                    float: format.float,
                }),
                refused: None,
            },
            pipe,
        ))
    }
}

#[cfg(target_os = "macos")]
mod exclusive {
    use super::*;

    pub(super) fn open(
        id: Option<&str>,
        rate: u32,
        source_bits: Option<u16>,
        depth: BitDepthChoice,
        controls: &Arc<Controls>,
    ) -> Result<(LiveStream, Pipe), ExclusiveRefusal> {
        let wanted = move |device_rate| exclusive_candidates(rate, device_rate, source_bits, depth);
        let (stream, pipe, format) = crate::mac_output::open_exclusive(id, wanted, controls)?;
        let samples = ExclusiveSamples {
            bits: u16::try_from(format.bits).unwrap_or(u16::MAX),
            float: format.float(),
        };
        let stream = LiveStream {
            exclusive: Some(samples),
            ..LiveStream::on_mac(stream)
        };
        Ok((stream, pipe))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod exclusive {
    use super::*;

    pub(super) fn open(
        _id: Option<&str>,
        _rate: u32,
        _source_bits: Option<u16>,
        _depth: BitDepthChoice,
        _controls: &Arc<Controls>,
    ) -> Result<(LiveStream, Pipe), ExclusiveRefusal> {
        Err(ExclusiveRefusal::Unsupported)
    }
}

fn matching_configs(
    default: &cpal::SupportedStreamConfig,
    supported: impl Iterator<Item = cpal::SupportedStreamConfigRange>,
    rate: u32,
) -> Vec<cpal::SupportedStreamConfig> {
    let mut configs: Vec<_> = supported
        .filter_map(|range| range.try_with_sample_rate(rate))
        // Matching the rate should not cost channels compared with the default.
        .filter(|config| config.channels() >= default.channels())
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
    format: Format,
    rest: bool,
    controls: &Arc<Controls>,
) -> Result<(Stream, Pipe, Arc<AtomicBool>), ()> {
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
    if !rest {
        stream.play().map_err(|_| ())?;
    }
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

    fn layouts(candidates: &[Candidate]) -> Vec<(u32, u16, u16, bool)> {
        candidates
            .iter()
            .map(|c| (c.rate, c.container_bits, c.valid_bits, c.float))
            .collect()
    }

    /// The queue is filled for `format` and emptied for `config`. With other channels in one of them the sound would play at
    /// another speed.
    #[track_caller]
    fn assert_same_layout(format: Format, config: &SupportedStreamConfig) {
        assert_eq!(
            (format.rate, format.channels),
            (config.sample_rate(), usize::from(config.channels()))
        );
    }

    #[test]
    fn exclusive_formats_put_the_source_rate_first_and_the_smallest_exact_depth_before_wider_ones()
    {
        // A 16-bit 44.1 kHz file on a 48 kHz device: 44.1 kHz in every depth first, 16-bit leading; then 48 kHz.
        let offered = exclusive_candidates(44_100, 48_000, Some(16), BitDepthChoice::Source);
        assert_eq!(
            layouts(&offered[..5]),
            [
                (44_100, 16, 16, false),
                (44_100, 32, 24, false),
                (44_100, 24, 24, false),
                (44_100, 32, 32, false),
                (44_100, 32, 32, true),
            ]
        );
        assert!(offered[5..].iter().all(|c| c.rate == 48_000));
        assert_eq!(offered.len(), 10);
        // A 24-bit file leads with 24 bits; 16 bits, which would lose bits, comes last.
        let deep = exclusive_candidates(96_000, 96_000, Some(24), BitDepthChoice::Source);
        assert_eq!(deep.len(), 5, "the same rate is not offered twice");
        assert_eq!(layouts(&deep[..1]), [(96_000, 32, 24, false)]);
        assert_eq!(layouts(&deep[4..]), [(96_000, 16, 16, false)]);
        // A compressed file has no depth: 24 bits holds its decoded samples.
        let lossy = exclusive_candidates(44_100, 48_000, None, BitDepthChoice::Source);
        assert_eq!(layouts(&lossy[..1]), [(44_100, 32, 24, false)]);
        // A chosen depth leads, and the rest follow without repeats.
        let fixed = exclusive_candidates(48_000, 48_000, Some(24), BitDepthChoice::Bits16);
        assert_eq!(
            layouts(&fixed[..2]),
            [(48_000, 16, 16, false), (48_000, 32, 24, false)]
        );
        assert_eq!(fixed.len(), 5);
        let float = exclusive_candidates(48_000, 48_000, Some(16), BitDepthChoice::Float32);
        assert_eq!(
            layouts(&float[..2]),
            [(48_000, 32, 32, true), (48_000, 16, 16, false)]
        );
        // An unknown source rate (0) offers only the device's rate.
        assert!(
            exclusive_candidates(0, 48_000, Some(16), BitDepthChoice::Source)
                .iter()
                .all(|c| c.rate == 48_000)
        );
    }

    #[test]
    fn a_stream_carries_the_next_file_only_when_nothing_is_lost() {
        let controls = Arc::new(Controls::default());
        let exclusive_source = StreamChoice {
            exclusive: true,
            ..StreamChoice::default()
        };
        let (mut stream, _pipe, _render) = LiveStream::fake(44_100, &controls);
        stream.exclusive = Some(ExclusiveSamples {
            bits: 16,
            float: false,
        });
        let opened_for_16 = OutputRequest::new(None, 44_100, Some(16), exclusive_source);
        assert!(stream.carries(&opened_for_16, 44_100, Some(16)));
        assert!(
            stream.carries(&opened_for_16, 44_100, None),
            "a compressed file fits any stream"
        );
        assert!(
            !stream.carries(&opened_for_16, 44_100, Some(24)),
            "a 24-bit file needs a deeper stream"
        );
        assert!(
            !stream.carries(&opened_for_16, 48_000, Some(16)),
            "another rate needs a new stream"
        );
        // The device only took 16 bits for a 24-bit file: opening again would give the same, so it is kept.
        let opened_for_24 = OutputRequest::new(None, 44_100, Some(24), exclusive_source);
        assert!(stream.carries(&opened_for_24, 44_100, Some(24)));
        // A fixed depth or a fixed rate takes every file.
        let fixed = StreamChoice {
            exclusive: true,
            rate: SampleRateChoice::Hz48000,
            depth: BitDepthChoice::Bits16,
        };
        let opened_fixed = OutputRequest::new(None, 44_100, Some(16), fixed);
        assert_eq!(
            opened_fixed.source_bits, None,
            "a fixed depth does not depend on the file"
        );
        assert_eq!(opened_fixed.stream_rate(), 48_000);
        assert!(stream.carries(&opened_fixed, 96_000, Some(24)));
        // A shared stream never cares about depth, and its request does not keep it.
        let (shared, _pipe, _render) = LiveStream::fake(44_100, &controls);
        let opened_shared = OutputRequest::new(None, 44_100, Some(16), StreamChoice::default());
        assert_eq!(opened_shared.source_bits, None);
        assert!(shared.carries(&opened_shared, 44_100, Some(24)));
        // Another rate needs a new shared stream too, except on a Mac.
        assert!(!shared.carries_on(false, &opened_shared, 48_000, Some(24)));
    }

    /// On a Mac a shared stream runs at the device's rate, whatever the file's, so it plays every file and is not closed
    /// and opened again between songs of different rates.
    #[test]
    fn a_shared_stream_on_a_mac_carries_files_of_every_rate() {
        const MAC: bool = true;
        let controls = Arc::new(Controls::default());
        let (stream, _pipe, _render) = LiveStream::fake(48_000, &controls);
        let fixed = StreamChoice {
            rate: SampleRateChoice::Hz96000,
            ..StreamChoice::default()
        };
        for choice in [StreamChoice::default(), fixed] {
            let active = OutputRequest::new(None, 44_100, Some(16), choice);
            for (rate, bits) in [(44_100, Some(16)), (96_000, Some(24)), (0, None)] {
                assert!(
                    stream.carries_on(MAC, &active, rate, bits),
                    "{choice:?} at {rate} Hz"
                );
            }
        }
        // What the worker asks follows the system it runs on.
        let active = OutputRequest::new(None, 44_100, Some(16), StreamChoice::default());
        assert_eq!(
            stream.carries(&active, 96_000, Some(24)),
            cfg!(target_os = "macos")
        );
    }

    /// In exclusive mode a Mac's stream follows the file like everywhere else. So does the shared stream that plays in its
    /// place when the device refused: it may take the rate of the next file.
    #[test]
    fn exclusive_mode_on_a_mac_is_asked_for_again_at_another_rate() {
        const MAC: bool = true;
        let controls = Arc::new(Controls::default());
        let choice = StreamChoice {
            exclusive: true,
            ..StreamChoice::default()
        };
        let active = OutputRequest::new(None, 192_000, Some(24), choice);
        let samples = ExclusiveSamples {
            bits: 24,
            float: false,
        };
        for (exclusive, refused) in [
            (Some(samples), None),
            (None, Some(ExclusiveRefusal::NoFormat)),
        ] {
            let (mut stream, _pipe, _render) = LiveStream::fake(48_000, &controls);
            stream.exclusive = exclusive;
            stream.refused = refused;
            assert!(stream.carries_on(MAC, &active, 192_000, Some(24)));
            assert!(!stream.carries_on(MAC, &active, 44_100, Some(24)));
        }
    }

    #[test]
    fn a_device_rests_after_five_seconds_with_nothing_to_play_and_only_on_a_mac() {
        for (ms, on_a_mac) in [(0, false), (4_999, false), (5_000, true), (60_000, true)] {
            let idle = Some(Duration::from_millis(ms));
            assert_eq!(rests(true, idle), on_a_mac, "{ms} ms");
            assert!(!rests(false, idle), "{ms} ms");
        }
        assert!(rests(true, None), "nothing to play since it opened");
        assert!(!rests(false, None));
    }

    #[test]
    fn a_shared_stream_takes_the_devices_rate_on_a_mac_and_the_wanted_one_elsewhere() {
        for device in [44_100, 48_000, 96_000] {
            for wanted in [0, 44_100, 48_000, 96_000, 192_000] {
                assert_eq!(shared_rate(true, wanted, device), device);
                assert_eq!(shared_rate(false, wanted, device), wanted);
            }
        }
    }

    /// Asking a Mac's device for another rate changes it for every app, so there no try may name one, even when the device
    /// offers it or refuses to open. Elsewhere the wanted rate comes first.
    #[test]
    fn a_shared_stream_never_asks_a_mac_for_another_rate() {
        let mac = cfg!(target_os = "macos");
        let default =
            SupportedStreamConfig::new(2, 48_000, SupportedBufferSize::Unknown, SampleFormat::F32);
        let range = SupportedStreamConfigRange::new(
            2,
            44_100,
            96_000,
            SupportedBufferSize::Unknown,
            SampleFormat::F32,
        );
        let tried = |wanted: u32, takes: bool| {
            let mut rates = Vec::new();
            let opened = open_configured(default, [range].into_iter(), wanted, |config, format| {
                assert_same_layout(format, &config);
                rates.push(config.sample_rate());
                takes.then_some(config.sample_rate())
            });
            (opened, rates)
        };
        for wanted in [44_100, 96_000] {
            let rate = if mac { 48_000 } else { wanted };
            assert_eq!(tried(wanted, true), (Some(rate), vec![rate]));
            let (opened, rates) = tried(wanted, false);
            assert_eq!(opened, None);
            assert_eq!(rates.first(), Some(&rate));
            assert_eq!(
                rates.last(),
                Some(&48_000),
                "at last as the device runs now"
            );
            assert!(
                !mac || rates.iter().all(|rate| *rate == 48_000),
                "{rates:?}"
            );
        }
        // The device's own rate, or one it does not offer, opens as the device runs now.
        for wanted in [0, 48_000, 192_000] {
            assert_eq!(tried(wanted, true), (Some(48_000), vec![48_000]));
        }
    }

    /// The driver is asked for its list of formats only when its own configuration is not enough.
    #[test]
    fn a_device_is_not_asked_for_its_formats_when_its_own_fits() {
        let default =
            SupportedStreamConfig::new(2, 48_000, SupportedBufferSize::Unknown, SampleFormat::F32);
        let supported = std::iter::from_fn(|| -> Option<SupportedStreamConfigRange> {
            panic!("the list was read")
        });
        assert_eq!(
            open_configured(default, supported, 48_000, |config, _| Some(config)),
            Some(default)
        );
    }

    /// The question comes at start and as Settings opens, so on a Mac it must leave the device alone: Banana only asks who
    /// holds it. Elsewhere the device is opened, and refuses when another program holds it for itself.
    #[test]
    fn a_mac_answers_for_the_web_players_without_opening_the_device() {
        for yes in [true, false] {
            let on_a_mac = takes_shared_stream_on(true, || !yes, || panic!("it was opened"));
            assert_eq!(on_a_mac, yes);
            let elsewhere = takes_shared_stream_on(false, || panic!("a Mac's question"), || yes);
            assert_eq!(elsewhere, yes);
        }
        // What the engine asks follows the system it runs on. No device has this id, so opening it fails.
        let answer = takes_shared_stream("no such device");
        assert_eq!(answer, cfg!(target_os = "macos"));
    }

    /// What a fake device at 48 kHz is asked for, and what it opened with. It has its own configuration and a wider one in
    /// its list, and takes only the try `takes` says yes to, counted from 1.
    fn tries_of_a_device(
        takes: impl Fn(usize, u16) -> bool,
    ) -> (Option<SupportedStreamConfig>, Vec<u16>) {
        let default =
            SupportedStreamConfig::new(2, 48_000, SupportedBufferSize::Unknown, SampleFormat::F32);
        let wider = SupportedStreamConfigRange::new(
            8,
            44_100,
            96_000,
            SupportedBufferSize::Unknown,
            SampleFormat::F32,
        );
        let mut channels = Vec::new();
        let opened = open_configured(default, [wider].into_iter(), 48_000, |config, format| {
            assert_same_layout(format, &config);
            assert_eq!(config.sample_rate(), 48_000);
            channels.push(config.channels());
            takes(channels.len(), config.channels()).then_some(config)
        });
        (opened, channels)
    }

    /// A Mac's device with more than one stream has a list that is wider than its own configuration.
    #[test]
    fn a_device_that_refuses_its_own_configuration_opens_with_one_from_its_list() {
        let (opened, tried) = tries_of_a_device(|_, channels| channels == 8);
        assert_eq!(opened.map(|config| config.channels()), Some(8));
        assert_eq!(tried, [2, 8]);
    }

    /// The first refusal may have been only for a moment, so the device's own configuration also comes last.
    #[test]
    fn a_device_that_refuses_every_configuration_is_asked_for_its_own_again() {
        let (opened, tried) = tries_of_a_device(|attempt, _| attempt == 3);
        assert_eq!(opened.map(|config| config.channels()), Some(2));
        assert_eq!(tried, [2, 8, 2]);
    }

    /// A Mac's device can run faster than any file, and its rate is the only one tried there. Elsewhere, and in exclusive
    /// mode, the limit is the files' own.
    #[test]
    fn a_shared_stream_follows_a_mac_device_up_to_768_khz() {
        let takes = |format: Option<Format>| format.map(|format| (format.rate, format.channels));
        for (rate, on_a_mac, elsewhere) in [
            (384_000, true, true),
            (384_001, true, false),
            (705_600, true, false),
            (768_000, true, false),
            (768_001, false, false),
        ] {
            let layout = Some((rate, 2));
            assert_eq!(
                takes(Format::shared(true, rate, 2)),
                layout.filter(|_| on_a_mac)
            );
            assert_eq!(
                takes(Format::shared(false, rate, 2)),
                layout.filter(|_| elsewhere)
            );
            assert_eq!(takes(Format::new(rate, 2)), layout.filter(|_| elsewhere));
        }
        // A frame has room for 32 channels, so a layout with more is skipped on every system.
        for mac in [true, false] {
            assert_eq!(takes(Format::shared(mac, 48_000, 32)), Some((48_000, 32)));
            assert_eq!(takes(Format::shared(mac, 48_000, 33)), None);
        }
        // What opens the device follows the system it runs on.
        for rate in [705_600, 768_000] {
            let default = SupportedStreamConfig::new(
                2,
                rate,
                SupportedBufferSize::Unknown,
                SampleFormat::F32,
            );
            let opened = open_configured(default, std::iter::empty(), 44_100, |config, format| {
                Some((config, format.rate, format.channels))
            });
            let mac = cfg!(target_os = "macos");
            assert_eq!(opened, mac.then_some((default, rate, 2)));
        }
    }

    /// Frames in, device bytes out: the file's 16-bit samples arrive unchanged at full volume with nothing in the path,
    /// and are dithered once the volume changes them.
    #[test]
    fn an_exclusive_16_bit_stream_receives_the_files_own_samples_until_something_changes_them() {
        let controls = Arc::new(Controls::default());
        controls.playing.store(true, Ordering::Release);
        let (_stream, mut pipe, render) = LiveStream::fake(44_100, &controls);
        let values: Vec<i16> = (0..6_000)
            .map(|n| ((n * 7919) % 65_536 - 32_768) as i16)
            .collect();
        for (index, value) in values.iter().enumerate() {
            let frame = Frame::new(
                0,
                index as u64 + 1,
                &[f32::from(*value) / 32_768.0],
                Norm::UNITY,
            )
            .exact16(true);
            assert!(pipe.ring.push(frame).is_ok());
        }
        let mut fill = ExclusiveRender::new(render, PcmKind::I16);
        let mut bytes = vec![0_u8; 2_000 * 2];
        fill.fill(&mut bytes, Duration::from_millis(5));
        let out: Vec<i16> = bytes
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(out, values[..2_000], "bit-perfect at full volume");
        // Half volume: the samples change, so they are scaled and dithered, never truncated to the same values.
        controls.gain.store(
            crate::worker::volume(50, false).to_bits(),
            Ordering::Relaxed,
        );
        // The first block holds the 10 ms ramp down; the second is at the new level throughout.
        fill.fill(&mut bytes, Duration::from_millis(5));
        fill.fill(&mut bytes, Duration::from_millis(5));
        assert!(!fill.render.untouched());
        let quiet: Vec<i16> = bytes
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        let mut moved = 0;
        for (out, value) in quiet.iter().zip(&values[4_000..]) {
            let ideal = f64::from(*value) * 0.125;
            assert!((f64::from(*out) - ideal).abs() <= 1.5, "{out} vs {ideal}");
            moved += usize::from(f64::from(*out) != ideal.round());
        }
        assert!(
            moved > 0,
            "dither is applied once the samples are no longer the file's"
        );
    }

    fn i16s(bytes: &[u8]) -> Vec<i16> {
        bytes
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect()
    }

    /// One 16-bit stream outliving a song: a 16-bit file passes exactly, and the next file, deeper or compressed, is
    /// dithered by its own marking, whatever the stream was opened for.
    #[test]
    fn dither_follows_each_files_own_depth_on_a_shared_16_bit_stream() {
        let controls = Arc::new(Controls::default());
        controls.playing.store(true, Ordering::Release);
        let (_stream, mut pipe, render) = LiveStream::fake(44_100, &controls);
        // 2,000 frames of a 16-bit file, then 2,000 of a file whose samples fall between 16-bit steps (24-bit or lossy).
        let first: Vec<i16> = (0..2_000).map(|n| (n * 13 - 13_000) as i16).collect();
        for (index, value) in first.iter().enumerate() {
            let frame = Frame::new(
                0,
                index as u64 + 1,
                &[f32::from(*value) / 32_768.0],
                Norm::UNITY,
            )
            .exact16(true);
            assert!(pipe.ring.push(frame).is_ok());
        }
        let deeper: Vec<f32> = (0..2_000)
            .map(|n| (n as f32 * 13.0 + 0.5 - 13_000.0) / 32_768.0)
            .collect();
        for (index, value) in deeper.iter().enumerate() {
            let frame = Frame::new(0, 2_001 + index as u64, &[*value], Norm::UNITY);
            assert!(pipe.ring.push(frame).is_ok());
        }
        let mut fill = ExclusiveRender::new(render, PcmKind::I16);
        let mut bytes = vec![0_u8; 2_000 * 2];
        fill.fill(&mut bytes, Duration::from_millis(5));
        assert_eq!(i16s(&bytes), first, "the 16-bit file arrives unchanged");
        assert!(fill.render.exact_16_bit());
        fill.fill(&mut bytes, Duration::from_millis(5));
        assert!(!fill.render.exact_16_bit());
        let out = i16s(&bytes);
        // Undithered rounding of x.5 would land every sample on the same side; dither spreads them across both.
        let up = out
            .iter()
            .zip(&deeper)
            .filter(|(o, d)| f32::from(**o) > **d * 32_768.0)
            .count();
        assert!(
            up > 400 && up < 1_600,
            "dithered, not truncated: {up} of 2000 rounded up"
        );
        assert!(
            out.iter()
                .zip(&deeper)
                .all(|(o, d)| (f32::from(*o) - d * 32_768.0).abs() <= 1.5)
        );
    }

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
