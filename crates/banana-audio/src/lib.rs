//! Native local-file playback. The caller exchanges commands and reports only.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use banana_core::ids::LocalId;
use banana_core::player::{PlayerCommand, PlayerReport};
use banana_core::sound::{AudioLevels, Loudness, OutputQuality, SoundSettings};
use banana_playback::{EngineError, EngineKind, PlaybackEngine};

mod decode;
mod dsp;
mod fade;
mod frames;
mod loudness;
mod meter;
mod opus;
mod output;
// Only exclusive mode writes a device's own sample format, and Banana has that mode only on Windows.
#[cfg(any(windows, test))]
mod pcm;
mod worker;

#[cfg(test)]
type TestOutput = Arc<
    dyn Fn(
            &output::OutputRequest,
            &Arc<output::Controls>,
        ) -> Option<(output::LiveStream, output::Pipe)>
        + Send
        + Sync,
>;

#[derive(Default)]
struct OutputSettings {
    preferred: Option<String>,
    /// Exclusive mode, rate, bit depth and resampler for local files.
    quality: OutputQuality,
    #[cfg(test)]
    test_output: Option<TestOutput>,
    /// In tests: whether the system default output counts as held by another app.
    #[cfg(test)]
    test_output_busy: bool,
    info: banana_playback::NativeOutput,
}

/// Resolves a local identifier against the current library index.
pub trait PathResolver {
    fn resolve(&self, id: &LocalId) -> Option<PathBuf>;
}

/// Clock for the silent sink. Playback only advances when the caller advances it.
#[derive(Clone, Debug, Default)]
pub struct ManualClock {
    nanos: Arc<AtomicU64>,
    #[cfg(test)]
    capture: Arc<std::sync::Mutex<(Vec<f32>, u64)>>,
}

impl ManualClock {
    pub fn advance(&self, elapsed: Duration) {
        let ns = elapsed.as_nanos().min(u128::from(u64::MAX)) as u64;
        let _ = self
            .nanos
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                Some(current.saturating_add(ns))
            });
    }

    #[cfg(test)]
    fn record(&self, output: &[f32], rendered: u64) {
        let mut capture = self.capture.lock().unwrap();
        capture.0.extend_from_slice(output);
        capture.1 = rendered;
    }
}

/// Selects a real output device or a device-free, manually clocked sink.
#[derive(Debug)]
pub enum SinkFactory {
    Null {
        rate: u32,
        channels: u16,
        clock: ManualClock,
    },
    Cpal,
}

enum EngineCmd {
    Player(Box<PlayerCommand>),
    RefreshOutputDevices,
    #[cfg(test)]
    Panic,
    /// Goes on as if this long had passed since the output last had something to do.
    #[cfg(test)]
    Idle(Duration),
}

/// A report and how many seeks the worker had taken when it made it.
struct Dated {
    seeks: u32,
    report: PlayerReport,
}

pub struct NativeEngine {
    commands: Sender<EngineCmd>,
    reports: Receiver<Dated>,
    /// How many seeks went to the worker, and where the last one goes.
    seeks: u32,
    sought_ms: u32,
    controls: Arc<output::Controls>,
    output_settings: Option<Arc<std::sync::Mutex<OutputSettings>>>,
}

impl std::fmt::Debug for NativeEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeEngine").finish_non_exhaustive()
    }
}

impl NativeEngine {
    /// Spawns the decoder and output workers. Device discovery runs asynchronously.
    pub fn new(resolver: Arc<dyn PathResolver + Send + Sync>, sink: SinkFactory) -> Self {
        let (commands, command_rx) = channel();
        let (report_tx, reports) = channel();
        let (device_tx, device_rx) = channel();
        let controls = Arc::new(output::Controls::default());

        let output_settings = if matches!(&sink, SinkFactory::Cpal) {
            Some(Arc::new(std::sync::Mutex::new(OutputSettings::default())))
        } else {
            let epoch = match &sink {
                SinkFactory::Null { clock, .. } => clock.nanos.load(Ordering::Acquire),
                SinkFactory::Cpal => unreachable!(),
            };
            let output_controls = controls.clone();
            let failed_device = device_tx.clone();
            if thread::Builder::new()
                .name("banana-out".into())
                .spawn(move || output::run_null(sink, epoch, output_controls, device_tx))
                .is_err()
            {
                let _ = failed_device.send(output::DeviceEvent::Unavailable);
            }
            None
        };
        let decoder_settings = output_settings.clone();
        let decoder_controls = controls.clone();
        let failure_controls = controls.clone();
        if thread::Builder::new()
            .name("banana-decode".into())
            .spawn(move || {
                worker::run(
                    resolver,
                    decoder_controls,
                    command_rx,
                    report_tx,
                    device_rx,
                    decoder_settings,
                );
            })
            .is_err()
        {
            failure_controls.stop.store(true, Ordering::Release);
        }

        Self {
            commands,
            reports,
            seeks: 0,
            sought_ms: 0,
            controls,
            output_settings,
        }
    }
}

impl PlaybackEngine for NativeEngine {
    fn native_output(&self) -> Option<banana_playback::NativeOutput> {
        Some(self.output_settings.as_ref()?.lock().unwrap().info.clone())
    }

    fn refresh_output_devices(&mut self) {
        if self.output_settings.is_some() {
            let _ = self.commands.send(EngineCmd::RefreshOutputDevices);
        }
    }

    fn select_output_device(&mut self, device: Option<String>) {
        if let Some(settings) = &self.output_settings {
            let mut settings = settings.lock().unwrap();
            if settings.preferred != device {
                settings.preferred = device;
                settings.info.switch_failed = false;
            }
        }
    }

    fn web_output_device(&mut self, id: &str) -> Option<banana_playback::WebDevice> {
        self.output_settings.as_ref()?;
        let device = banana_playback::web_device(&output::devices(), id)?;
        output::takes_shared_stream(id).then_some(device)
    }

    fn set_output_quality(&mut self, quality: OutputQuality) {
        if let Some(settings) = &self.output_settings {
            let mut settings = settings.lock().unwrap();
            if settings.quality != quality {
                settings.quality = quality;
                // A new choice deserves a new attempt, even after a device that could not be switched to.
                settings.info.switch_failed = false;
            }
        }
    }

    fn kind(&self) -> EngineKind {
        EngineKind::Native
    }

    fn playhead(&self) -> Option<banana_playback::Playhead> {
        *self
            .controls
            .playhead
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn apply(&mut self, cmd: &PlayerCommand) -> Result<(), EngineError> {
        if let PlayerCommand::Seek { position_ms } = cmd {
            self.seeks = self.seeks.wrapping_add(1);
            self.sought_ms = *position_ms;
        }
        self.commands
            .send(EngineCmd::Player(Box::new(cmd.clone())))
            .map_err(|_| EngineError::Crashed)
    }

    fn drain_reports(&mut self) -> Vec<PlayerReport> {
        // A place from before the last seek is out of date: the listener would see the song jump back for a moment.
        let (seeks, sought_ms) = (self.seeks, self.sought_ms);
        self.reports
            .try_iter()
            .filter_map(|Dated { seeks: at, report }| match report {
                PlayerReport::Position { .. } if at != seeks => None,
                PlayerReport::Paused { entry, .. } if at != seeks => Some(PlayerReport::Paused {
                    entry,
                    position_ms: sought_ms,
                }),
                report => Some(report),
            })
            .collect()
    }

    fn set_sound(&mut self, sound: &SoundSettings) {
        self.controls.sound.set(&sound.sanitized());
    }

    fn set_gain(&mut self, gain: u16) {
        let gain = f32::from(gain.min(1_000)) / 1_000.0;
        self.controls.blend.store(gain.to_bits(), Ordering::Relaxed);
    }

    fn shapes_sound(&self) -> bool {
        true
    }

    fn loudness(&self) -> Loudness {
        self.controls.sound.loudness()
    }

    fn levels(&self) -> Option<AudioLevels> {
        meter::unpack(self.controls.levels.load(Ordering::Relaxed))
    }
}

impl Drop for NativeEngine {
    fn drop(&mut self) {
        self.controls.stop.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests;
