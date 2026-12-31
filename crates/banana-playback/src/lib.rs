//! Playback engine contract and a scripted virtual-time implementation.

use banana_core::player::{PlayerWindow, WindowRev, WindowSlot};

use banana_core::ids::{EntryId, TrackIdentity};
use banana_core::player::{PlayerCommand, PlayerReport, UnavailableReason};
use banana_core::sound::{AudioLevels, Loudness, OutputQuality, SoundSettings};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    Fake,
    Web,
    Native,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    #[error("engine is not ready")]
    NotReady,
    #[error("engine crashed")]
    Crashed,
    #[error("command rejected")]
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputDevice {
    pub id: String,
    pub name: String,
    pub system_default: bool,
}

/// How the output stream reaches the device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OutputMode {
    /// Through the system's mixer, with every other app's sound.
    #[default]
    Shared,
    /// Exclusive mode: Banana alone, and nothing mixes the samples on the way or converts them to other ones.
    Exclusive,
}

/// Why the device was not opened in exclusive mode when the listener asked for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ExclusiveRefusal {
    /// Windows is set not to let apps take this device ("Allow applications to take exclusive control" is off). A Mac has
    /// no such setting.
    NotAllowed,
    /// Another app already has the device in exclusive mode.
    InUse,
    /// The device took none of the formats Banana offered.
    NoFormat,
    /// The device could not be opened, or stopped answering while it opened.
    Failed,
    /// This system has no exclusive mode.
    Unsupported,
}

/// What the engine knows about the stream the current local song plays through. Nothing here is a guess: what the system
/// does not say is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputPath {
    #[serde(skip)]
    pub entry: EntryId,
    pub source_rate: u32,
    pub stream_rate: u32,
    pub used_system_fallback: bool,
    /// The file's own bit depth. None for compressed files, which have none, or when the file does not say.
    pub source_bits: Option<u16>,
    /// The file's channel count, once known, and the stream's. When they differ Banana copies a mono file to every
    /// channel or keeps only the first channels of a wider file.
    pub source_channels: Option<u16>,
    pub stream_channels: u16,
    pub mode: OutputMode,
    /// The bits of each sample the device receives. Only known in exclusive mode: in shared mode the system does not report
    /// what its mixer sends on.
    pub stream_bits: Option<u16>,
    /// The stream carries 32-bit floating point samples rather than integers.
    pub stream_float: bool,
    /// Exclusive mode was asked for but not given, so the stream is shared.
    pub exclusive_refused: Option<ExclusiveRefusal>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeOutput {
    pub devices: Vec<OutputDevice>,
    pub path: Option<OutputPath>,
    pub switch_failed: bool,
}

/// The output a web player (Apple Music, SoundCloud) should use. Those players cannot take Windows' device id, so the
/// chosen device is named the way Windows names it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebOutput {
    /// Counts the choices, so a player's answer about an older one is ignored.
    pub seq: u32,
    /// None follows the Windows default.
    pub device: Option<WebDevice>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct WebDevice {
    pub name: String,
    /// Which of the `of` devices with this name, counted from 0 in Windows' own order.
    pub nth: u32,
    pub of: u32,
}

/// The place of `id` among `devices`, for [`WebOutput`].
pub fn web_device(devices: &[OutputDevice], id: &str) -> Option<WebDevice> {
    let name = &devices.iter().find(|device| device.id == id)?.name;
    let mut same = devices.iter().filter(|device| device.name == *name);
    let nth = same.clone().position(|device| device.id == id)?;
    Some(WebDevice {
        name: name.clone(),
        nth: u32::try_from(nth).ok()?,
        of: u32::try_from(same.by_ref().count()).ok()?,
    })
}

/// Where an engine's song is, as last heard: `position_ms` came out of the speakers at `at`. Only an engine that knows
/// when its sound is heard gives one; listen together uses it to line two players up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Playhead {
    pub entry: EntryId,
    pub position_ms: u32,
    pub at: std::time::Instant,
    pub playing: bool,
}

pub trait PlaybackEngine {
    fn playhead(&self) -> Option<Playhead> {
        None
    }
    fn native_output(&self) -> Option<NativeOutput> {
        None
    }
    fn refresh_output_devices(&mut self) {}
    fn select_output_device(&mut self, _device: Option<String>) {}
    /// The chosen device as a web player can find it, when it is there and takes a shared stream now. None means the
    /// web players have to stay on the Windows default.
    fn web_output_device(&mut self, _id: &str) -> Option<WebDevice> {
        None
    }
    /// Hands the engine the listener's output choices for local files: exclusive mode, rate, bit depth and resampler.
    /// An engine without its own output ignores them.
    fn set_output_quality(&mut self, _quality: OutputQuality) {}

    fn kind(&self) -> EngineKind;
    fn apply(&mut self, cmd: &PlayerCommand) -> Result<(), EngineError>;
    /// Drains reports in the order they happened.
    fn drain_reports(&mut self) -> Vec<PlayerReport>;
    /// Hands the engine the listener's equalizer and loudness choices. An engine that does
    /// not shape its own audio ignores them.
    fn set_sound(&mut self, _sound: &SoundSettings) {}
    /// How much of the listener's volume it plays at, in thousandths. Less than all of it only while a song from another
    /// player blends with its own. An engine without its own output ignores it.
    fn set_gain(&mut self, _gain: u16) {}
    /// Whether this engine shapes the audio it plays. Only then do the sound choices mean anything.
    fn shapes_sound(&self) -> bool {
        false
    }
    /// Where the loudness of the song playing now comes from.
    fn loudness(&self) -> Loudness {
        Loudness::default()
    }
    /// How loud the song is at the moment it plays, for an engine that measures its own audio.
    fn levels(&self) -> Option<AudioLevels> {
        None
    }
}

#[derive(Clone, Debug)]
pub struct FakeScript {
    /// Delay before Accepted/Rejected for a slot. Default 200.
    pub confirm_delay_ms: u32,
    /// Identities the fake rejects, and why. BTreeMap for determinism.
    pub reject: std::collections::BTreeMap<TrackIdentity, UnavailableReason>,
    /// Reject only after this delay (tests delayed rejection). None = with confirm.
    pub late_reject_ms: Option<u32>,
    /// From this many ms before the end, the next song is buffered and a new
    /// window no longer changes what starts next (T4 handoff). Default 5000.
    pub handoff_lead_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeState {
    pub current: Option<EntryId>,
    pub buffered_next: Option<EntryId>,
    pub playing: bool,
    pub position_ms: u32,
    pub seeks_applied: u32,
    pub crashed: bool,
}

impl Default for FakeScript {
    fn default() -> Self {
        Self {
            confirm_delay_ms: 200,
            reject: std::collections::BTreeMap::new(),
            late_reject_ms: None,
            handoff_lead_ms: 5000,
        }
    }
}

#[derive(Debug)]
struct PendingReport {
    at: u64,
    report: PlayerReport,
}

#[derive(Debug)]
pub struct FakePlaybackEngine {
    script: FakeScript,
    now: u64,
    current: Option<WindowSlot>,
    next: [Option<WindowSlot>; 2],
    buffered: Option<WindowSlot>,
    playing: bool,
    position_ms: u32,
    seeks_applied: u32,
    crashed: bool,
    percent: u8,
    muted: bool,
    pending: Vec<PendingReport>,
    reports: Vec<PlayerReport>,
}

impl FakePlaybackEngine {
    pub fn new(script: FakeScript) -> Self {
        Self {
            script,
            now: 0,
            current: None,
            next: [None, None],
            buffered: None,
            playing: false,
            position_ms: 0,
            seeks_applied: 0,
            crashed: false,
            percent: 100,
            muted: false,
            pending: Vec::new(),
            reports: vec![PlayerReport::Ready],
        }
    }

    pub fn advance(&mut self, ms: u32) {
        let until = self.now + u64::from(ms);
        if self.crashed {
            self.now = until;
            return;
        }
        loop {
            self.release_reports();
            self.buffer();
            if self.end_due() {
                self.end_track();
                continue;
            }
            if self.now == until {
                break;
            }
            let next_report = self
                .pending
                .first()
                .map_or(until, |report| report.at.min(until));
            let step = self.next_boundary().map_or(next_report, |boundary| {
                next_report.min(self.now + u64::from(boundary))
            });
            if self.playing {
                self.position_ms = self.position_ms.saturating_add((step - self.now) as u32);
                if let Some(entry) = self.current.as_ref().map(|slot| slot.entry) {
                    self.reports.push(PlayerReport::Position {
                        entry,
                        position_ms: self.position_ms,
                    });
                }
            }
            self.now = step;
        }
    }

    pub fn crash(&mut self) {
        self.reset();
        self.reports.clear();
        self.reports.push(PlayerReport::EngineRestarted);
        self.crashed = true;
    }

    pub fn state(&self) -> FakeState {
        FakeState {
            current: self.current.as_ref().map(|slot| slot.entry),
            buffered_next: self.buffered.as_ref().map(|slot| slot.entry),
            playing: self.playing,
            position_ms: self.position_ms,
            seeks_applied: self.seeks_applied,
            crashed: self.crashed,
        }
    }

    fn reset(&mut self) {
        self.current = None;
        self.next = [None, None];
        self.buffered = None;
        self.playing = false;
        self.position_ms = 0;
        self.seeks_applied = 0;
        self.percent = 100;
        self.muted = false;
        self.pending.clear();
    }

    fn remaining(&self) -> Option<u32> {
        self.current
            .as_ref()?
            .track
            .duration_ms
            .map(|duration| duration.saturating_sub(self.position_ms))
    }

    fn end_due(&self) -> bool {
        self.playing && self.remaining() == Some(0)
    }

    fn next_boundary(&self) -> Option<u32> {
        if !self.playing {
            return None;
        }
        self.remaining().map(|remaining| {
            if self.buffered.is_none() && remaining > self.script.handoff_lead_ms {
                remaining - self.script.handoff_lead_ms
            } else {
                remaining
            }
        })
    }

    fn buffer(&mut self) {
        if self.playing
            && self.buffered.is_none()
            && self
                .remaining()
                .is_some_and(|remaining| remaining <= self.script.handoff_lead_ms)
        {
            self.buffered = self
                .next
                .iter()
                .flatten()
                .find(|slot| !self.script.reject.contains_key(&slot.track.identity))
                .cloned();
        }
    }

    fn end_track(&mut self) {
        if let Some(current) = &self.current {
            self.reports.push(PlayerReport::Ended {
                entry: current.entry,
            });
        }
        if let Some(slot) = self.buffered.take() {
            if let Some(index) = self
                .next
                .iter()
                .position(|next| next.as_ref().is_some_and(|next| next.entry == slot.entry))
            {
                // A skipped or unavailable slot before the handoff cannot follow it.
                self.next.rotate_left(index + 1);
                for next in &mut self.next[(1 - index)..] {
                    *next = None;
                }
            }
            self.position_ms = 0;
            self.reports
                .push(PlayerReport::Started { entry: slot.entry });
            self.current = Some(slot);
        } else {
            self.playing = false;
        }
    }

    fn schedule(&mut self, rev: WindowRev, slot: &WindowSlot) {
        let entry = slot.entry;
        let (delay, report) = match self.script.reject.get(&slot.track.identity) {
            Some(&reason) => (
                self.script
                    .late_reject_ms
                    .unwrap_or(self.script.confirm_delay_ms),
                PlayerReport::Rejected { rev, entry, reason },
            ),
            None => (
                self.script.confirm_delay_ms,
                PlayerReport::Accepted { rev, entry },
            ),
        };
        let at = self.now + u64::from(delay);
        let index = self.pending.partition_point(|pending| pending.at <= at);
        self.pending.insert(index, PendingReport { at, report });
    }

    fn release_reports(&mut self) {
        let count = self
            .pending
            .partition_point(|pending| pending.at <= self.now);
        for PendingReport { report, .. } in self.pending.drain(..count) {
            if let PlayerReport::Rejected { entry, .. } = report {
                if self
                    .current
                    .as_ref()
                    .is_some_and(|slot| slot.entry == entry)
                {
                    self.playing = false;
                }
            }
            self.reports.push(report);
        }
    }

    fn load(&mut self, window: &PlayerWindow) {
        let changed = self.current.as_ref().map(|slot| slot.entry)
            != window.current.as_ref().map(|slot| slot.entry);
        if changed {
            self.buffered = None;
            self.position_ms = window.position_ms;
        }
        self.current.clone_from(&window.current);
        self.next.clone_from(&window.next);
        self.playing = window.playing && self.current.is_some();
        self.crashed = false;
        for slot in window.current.iter().chain(window.next.iter().flatten()) {
            self.schedule(window.rev, slot);
        }
        if changed && self.playing {
            if let Some(current) = &self.current {
                self.reports.push(PlayerReport::Started {
                    entry: current.entry,
                });
            }
        }
        self.buffer();
        self.release_reports();
    }
}

impl PlaybackEngine for FakePlaybackEngine {
    fn kind(&self) -> EngineKind {
        EngineKind::Fake
    }

    fn apply(&mut self, cmd: &PlayerCommand) -> Result<(), EngineError> {
        if self.crashed
            && !matches!(
                cmd,
                PlayerCommand::LoadWindow(_) | PlayerCommand::ResetSession | PlayerCommand::Pause
            )
        {
            return Err(EngineError::Crashed);
        }
        match cmd {
            PlayerCommand::LoadWindow(window) => self.load(window),
            PlayerCommand::Play => {
                let slot = self.current.as_ref().ok_or(EngineError::NotReady)?;
                if self.remaining() == Some(0) {
                    self.position_ms = 0;
                    self.buffered = None;
                }
                if !self.playing {
                    self.reports
                        .push(PlayerReport::Started { entry: slot.entry });
                    self.playing = true;
                    self.buffer();
                }
            }
            PlayerCommand::Pause => {
                self.playing = false;
                if let Some(current) = &self.current {
                    self.reports.push(PlayerReport::Paused {
                        entry: current.entry,
                        position_ms: self.position_ms,
                    });
                }
            }
            PlayerCommand::Seek { position_ms } => {
                let current = self.current.as_ref().ok_or(EngineError::NotReady)?;
                self.position_ms = current
                    .track
                    .duration_ms
                    .map_or(*position_ms, |duration| duration.min(*position_ms));
                self.seeks_applied = self.seeks_applied.saturating_add(1);
                self.reports.push(PlayerReport::Position {
                    entry: current.entry,
                    position_ms: self.position_ms,
                });
                self.buffer();
            }
            PlayerCommand::SetVolume { percent, muted } => {
                if *percent > 100 {
                    return Err(EngineError::Rejected);
                }
                self.percent = *percent;
                self.muted = *muted;
            }
            PlayerCommand::ResetSession => {
                self.reset();
                self.crashed = false;
                self.reports.clear();
            }
        }
        Ok(())
    }

    fn drain_reports(&mut self) -> Vec<PlayerReport> {
        std::mem::take(&mut self.reports)
    }
}

#[cfg(test)]
mod tests;
