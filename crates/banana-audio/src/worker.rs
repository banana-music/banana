use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use banana_core::ids::{EntryId, TrackIdentity};
use banana_core::player::{
    PlayerCommand, PlayerReport, PlayerWindow, UnavailableReason, WindowSlot,
};

use banana_core::sound::{LoudnessSource, Normalization};

use crate::decode::Decoder;
use crate::loudness::{Analyzer, Entry, Key, Norm, Tags, key_of};
use crate::output::{self, Controls, DeviceEvent, Frame, LiveStream, Pipe};
use crate::{EngineCmd, OutputSettings, PathResolver};
use banana_playback::OutputPath;

const POLL: Duration = Duration::from_millis(2);
const POSITION_INTERVAL: Duration = Duration::from_millis(250);
type Resolver = dyn PathResolver + Send + Sync;

struct Slot {
    entry: EntryId,
    decoder: Decoder,
    /// The file's loudness tags, and the cache key for measuring it when it has none.
    tags: Tags,
    key: Option<Key>,
    opened: Instant,
    /// Settled once the song's gains are known.
    norm: Option<Norm>,
}

/// How long a song that is about to start waits for its measurement before it plays at its own level.
const MEASURE_WAIT: Duration = Duration::from_secs(3);

/// The loudness gains for the song at the front of the queue. `None` means wait: the song has
/// not started, it has no tags, and its measurement is still running.
fn norm_of(
    slot: &mut Slot,
    analyzer: &Analyzer,
    mode: Normalization,
    starting: bool,
) -> Option<Norm> {
    if let Some(norm) = slot.norm {
        return Some(norm);
    }
    if let Some(norm) = slot.tags.norm() {
        slot.norm = Some(norm);
        return Some(norm);
    }
    let Some(key) = &slot.key else {
        let norm = Norm::with_source(LoudnessSource::Unavailable);
        slot.norm = Some(norm);
        return Some(norm);
    };
    if mode == Normalization::Off {
        // Nothing is measured until the listener asks for normalization.
        return Some(Norm::UNITY);
    }
    analyzer.request(key);
    match analyzer.lookup(key) {
        Some(Entry::Done(Some(measured))) => {
            let norm = measured.norm();
            slot.norm = Some(norm);
            Some(norm)
        }
        Some(Entry::Done(None)) => {
            let norm = Norm::with_source(LoudnessSource::Unavailable);
            slot.norm = Some(norm);
            Some(norm)
        }
        _ if starting && slot.opened.elapsed() < MEASURE_WAIT => None,
        _ => Some(Norm::with_source(LoudnessSource::Measuring)),
    }
}

struct Span {
    entry: EntryId,
    // Frame counters are exclusive at the start and inclusive at the end.
    start: u64,
    end: Option<u64>,
    failure: Option<UnavailableReason>,
    position_ms: u32,
    started: bool,
    output: Option<OutputPath>,
}

struct Worker {
    analyzer: Analyzer,
    resolver: Arc<Resolver>,
    controls: Arc<Controls>,
    reports: Sender<PlayerReport>,
    pipe: Option<Pipe>,
    window: Option<PlayerWindow>,
    pending: VecDeque<Slot>,
    spans: VecDeque<Span>,
    samples: Vec<f32>,
    sample_cursor: usize,
    decoder_finished: bool,
    generation: u64,
    written: u64,
    submitted: u64,
    played: u64,
    latency: VecDeque<(Instant, u64)>,
    current: Option<EntryId>,
    current_ready: bool,
    position_ms: u32,
    last_position: u64,
    playing: bool,
    output_settings: Option<Arc<Mutex<OutputSettings>>>,
    stream: Option<LiveStream>,
    stream_request: Option<(Option<String>, u32)>,
    retry: Option<(Instant, usize)>,
    unavailable: bool,
}

pub(crate) fn run(
    resolver: Arc<Resolver>,
    controls: Arc<Controls>,
    commands: Receiver<EngineCmd>,
    reports: Sender<PlayerReport>,
    events: Receiver<DeviceEvent>,
    output_settings: Option<Arc<Mutex<OutputSettings>>>,
) {
    let analyzer = Analyzer::new({
        let controls = controls.clone();
        move || controls.stop.load(Ordering::Acquire)
    });
    let mut worker = Worker {
        analyzer,
        resolver,
        controls,
        reports,
        pipe: None,
        window: None,
        pending: VecDeque::new(),
        spans: VecDeque::new(),
        samples: Vec::new(),
        sample_cursor: 0,
        decoder_finished: false,
        generation: 0,
        written: 0,
        submitted: 0,
        played: 0,
        latency: VecDeque::new(),
        current: None,
        current_ready: false,
        position_ms: 0,
        last_position: 0,
        playing: false,
        output_settings,
        stream: None,
        stream_request: None,
        retry: None,
        unavailable: false,
    };
    worker.report(PlayerReport::Ready);
    let mut last_panic = None;
    while !worker.controls.stop.load(Ordering::Acquire) {
        match catch_unwind(AssertUnwindSafe(|| worker.step(&commands, &events))) {
            Ok(true) => {}
            Ok(false) => break,
            Err(_) => {
                worker.playing = false;
                worker.flush();
                if last_panic.is_some_and(|last: Instant| last.elapsed() < Duration::from_secs(10))
                {
                    worker.fail(UnavailableReason::OutputUnavailable);
                    break;
                }
                last_panic = Some(Instant::now());
                worker.window = None;
                worker.report(PlayerReport::EngineRestarted);
            }
        }
    }
    worker.controls.stop.store(true, Ordering::Release);
}

impl Worker {
    fn step(&mut self, commands: &Receiver<EngineCmd>, events: &Receiver<DeviceEvent>) -> bool {
        if self.stream.as_ref().is_some_and(LiveStream::failed) {
            self.observe();
            let position = self.position_ms;
            self.drop_stream();
            self.seek(position);
        }
        self.observe();
        for event in events.try_iter() {
            self.device(event);
        }
        match commands.recv_timeout(POLL) {
            Ok(EngineCmd::Player(cmd)) => self.command(*cmd),
            Ok(EngineCmd::RefreshOutputDevices) => {
                if let Some(settings) = &self.output_settings {
                    let devices = output::devices();
                    settings.lock().unwrap().info.devices = devices;
                }
            }
            #[cfg(test)]
            Ok(EngineCmd::Panic) => panic!("injected decoder panic"),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
        self.fill();
        true
    }

    fn report(&self, report: PlayerReport) {
        let _ = self.reports.send(report);
    }

    fn device(&mut self, event: DeviceEvent) {
        match event {
            DeviceEvent::Open(pipe) => self.pipe = Some(pipe),
            DeviceEvent::Unavailable => {
                self.unavailable = true;
                self.fail(UnavailableReason::OutputUnavailable);
            }
        }
    }

    fn command(&mut self, cmd: PlayerCommand) {
        match cmd {
            PlayerCommand::LoadWindow(window) => self.load(window),
            PlayerCommand::Play => {
                let device_changed = !self.playing
                    && self
                        .stream_request
                        .as_ref()
                        .zip(self.output_settings.as_ref())
                        .is_some_and(|(request, settings)| {
                            request.0 != settings.lock().unwrap().preferred
                        });
                if device_changed {
                    self.drop_stream();
                    self.seek(self.position_ms);
                }
                if self.unavailable {
                    self.fail(UnavailableReason::OutputUnavailable);
                } else {
                    self.playing = self.current_ready;
                }
            }
            PlayerCommand::Pause => {
                self.controls.playing.store(false, Ordering::Release);
                self.observe();
                self.playing = false;
                if let Some(entry) = self.current {
                    self.report(PlayerReport::Paused {
                        entry,
                        position_ms: self.position_ms,
                    });
                }
            }
            PlayerCommand::Seek { position_ms } => self.seek(position_ms),
            PlayerCommand::SetVolume { percent, muted } => {
                self.controls
                    .gain
                    .store(volume(percent, muted).to_bits(), Ordering::Relaxed);
            }
            PlayerCommand::ResetSession => {
                self.playing = false;
                self.flush();
                self.window = None;
                self.current = None;
                if self.output_settings.is_some() {
                    self.drop_stream();
                }
                self.position_ms = 0;
                self.report(PlayerReport::Ready);
            }
        }
    }

    fn drop_stream(&mut self) {
        self.controls.playing.store(false, Ordering::Release);
        self.stream = None;
        self.stream_request = None;
        self.pipe = None;
    }

    fn flush(&mut self) {
        self.retry = None;
        if let Some(settings) = &self.output_settings {
            settings.lock().unwrap().info.path = None;
        }
        self.controls.playing.store(false, Ordering::Release);
        self.generation += 1;
        self.controls
            .generation
            .store(self.generation, Ordering::Release);
        self.current_ready = false;
        self.pending.clear();
        self.spans.clear();
        self.samples.clear();
        self.sample_cursor = 0;
        self.decoder_finished = false;
        self.latency.clear();
        self.submitted = self.written;
        self.played = self.written;
        self.last_position = self.written;
    }

    fn load(&mut self, window: PlayerWindow) {
        let current = window.current.as_ref().map(|slot| slot.entry);
        let unchanged = self.window.as_ref().is_some_and(|old| {
            old.rev == window.rev && old.current.as_ref().map(|slot| slot.entry) == current
        });
        if unchanged {
            return;
        }

        // Acknowledge a gapless transition without throwing away its buffered audio.
        let promoted = current.is_some()
            && self.current == current
            && self.window.as_ref().is_some_and(|old| {
                old.next
                    .iter()
                    .flatten()
                    .any(|slot| Some(slot.entry) == current)
            })
            && self.matches_buffered_order(&window);
        if !promoted {
            self.flush();
            if self.output_settings.is_some() && self.current != current {
                self.drop_stream();
            }
            self.position_ms = window.position_ms;
        }
        self.current = current;
        self.playing = window.playing && current.is_some();

        for slot in window.current.iter().chain(window.next.iter().flatten()) {
            let buffered = promoted
                && (self.spans.iter().any(|span| span.entry == slot.entry)
                    || self
                        .pending
                        .iter()
                        .any(|pending| pending.entry == slot.entry));
            let result = if buffered {
                Ok(None)
            } else {
                self.open(
                    slot,
                    if Some(slot.entry) == current {
                        self.position_ms
                    } else {
                        0
                    },
                )
                .map(Some)
            };
            match result {
                Ok(opened) => {
                    if Some(slot.entry) == current {
                        self.current_ready = true;
                    }
                    if let Some(opened) = opened {
                        self.pending.push_back(opened);
                    }
                    self.report(PlayerReport::Accepted {
                        rev: window.rev,
                        entry: slot.entry,
                    });
                }
                Err(reason) => {
                    if Some(slot.entry) == current {
                        self.playing = false;
                    }
                    self.report(PlayerReport::Rejected {
                        rev: window.rev,
                        entry: slot.entry,
                        reason,
                    });
                }
            }
        }

        if !self.playing {
            self.controls.playing.store(false, Ordering::Release);
        }
        self.window = Some(window);
        if self.unavailable && self.current.is_some() {
            self.fail(UnavailableReason::OutputUnavailable);
        }
    }

    fn matches_buffered_order(&self, window: &PlayerWindow) -> bool {
        let remaining = self.spans.iter().map(|span| span.entry).chain(
            self.pending
                .iter()
                .filter(|slot| !self.spans.iter().any(|span| span.entry == slot.entry))
                .map(|slot| slot.entry),
        );
        let desired = window.current.iter().chain(window.next.iter().flatten());
        let desired: Vec<_> = desired.map(|slot| slot.entry).collect();
        let remaining: Vec<_> = remaining.collect();
        !remaining.is_empty() && desired.starts_with(&remaining)
    }

    fn open(&self, slot: &WindowSlot, position_ms: u32) -> Result<Slot, UnavailableReason> {
        let TrackIdentity::Local(id) = &slot.track.identity else {
            return Err(UnavailableReason::UnsupportedFormat);
        };
        let path = self
            .resolver
            .resolve(id)
            .ok_or(UnavailableReason::FileMissing)?;
        let mut decoder = Decoder::open(&path)?;
        if position_ms > 0 {
            decoder.seek(position_ms)?;
        }
        Ok(Slot {
            entry: slot.entry,
            tags: decoder.tags(),
            key: key_of(&path),
            opened: Instant::now(),
            norm: None,
            decoder,
        })
    }

    fn seek(&mut self, position_ms: u32) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let Some(entry) = self.current else { return };
        let mut slots = window
            .current
            .iter()
            .chain(window.next.iter().flatten())
            .skip_while(|slot| slot.entry != entry);
        let Some(current) = slots.next() else { return };
        self.flush();

        match self.open(current, position_ms) {
            Ok(opened) => {
                self.current_ready = true;
                self.position_ms = position_ms;
                self.pending.push_back(opened);
                self.report(PlayerReport::Position { entry, position_ms });
            }
            Err(reason) => {
                self.fail(reason);
                return;
            }
        }
        for slot in slots {
            match self.open(slot, 0) {
                Ok(opened) => self.pending.push_back(opened),
                Err(reason) => self.report(PlayerReport::Rejected {
                    rev: window.rev,
                    entry: slot.entry,
                    reason,
                }),
            }
        }
    }

    fn fail(&mut self, reason: UnavailableReason) {
        self.playing = false;
        self.controls.playing.store(false, Ordering::Release);
        if let Some(entry) = self.current {
            self.report(PlayerReport::Failed { entry, reason });
        }
    }

    fn prepare_output(&mut self) -> bool {
        let (Some(settings), Some(slot)) = (&self.output_settings, self.pending.front_mut()) else {
            return true;
        };
        let entry = slot.entry;
        // Keep a live track on its existing stream until a later load or resume.
        if self.spans.back().is_some_and(|span| span.entry == entry) {
            return true;
        }
        let rate = match slot.decoder.probe_rate() {
            Ok(Some(rate)) => rate,
            Ok(None) if slot.decoder.at_eof() => 0,
            Ok(None) => return false,
            Err(reason) => {
                self.decode_failed(entry, reason);
                return false;
            }
        };
        let requested = (settings.lock().unwrap().preferred.clone(), rate);
        if self.stream_request.as_ref() == Some(&requested) {
            return true;
        }
        // Keep the old stream alive until its final samples have reached the device.
        if !self.spans.is_empty() {
            return false;
        }
        if self.retry.is_some_and(|(at, _)| Instant::now() < at) {
            return false;
        }
        self.drop_stream();
        if let Some((stream, pipe)) =
            output::open_output(requested.0.as_deref(), rate, &self.controls)
        {
            self.stream = Some(stream);
            self.pipe = Some(pipe);
            self.stream_request = Some(requested);
            self.retry = None;
            return true;
        }
        let attempt = self.retry.map_or(0, |(_, attempt)| attempt);
        if let Some(&ms) = [500, 1_000, 2_000].get(attempt) {
            self.retry = Some((Instant::now() + Duration::from_millis(ms), attempt + 1));
        } else {
            self.retry = None;
            self.decode_failed(entry, UnavailableReason::OutputUnavailable);
        }
        false
    }

    fn fill(&mut self) {
        if !self.current_ready {
            return;
        }
        for _ in 0..32 {
            if !self.prepare_output() {
                break;
            }
            let Some(pipe) = &mut self.pipe else { return };
            let space = pipe.ring.slots();
            if space == 0 || self.pending.is_empty() {
                break;
            }
            let slot = &mut self.pending[0];
            let channels = pipe.format.channels;
            let starting = self
                .spans
                .back()
                .is_none_or(|span| span.entry != slot.entry);
            let mode = self.controls.sound.mode();
            // A song with no tags waits for its measurement before its first sound.
            let Some(norm) = norm_of(slot, &self.analyzer, mode, starting) else {
                break;
            };
            if self.sample_cursor == self.samples.len() && !self.decoder_finished {
                let result = slot.decoder.read(pipe.format, &mut self.samples);
                self.sample_cursor = 0;
                match result {
                    Ok(done) => self.decoder_finished = done,
                    Err(reason) => {
                        let entry = slot.entry;
                        self.decode_failed(entry, reason);
                        continue;
                    }
                }
            }

            if self
                .spans
                .back()
                .is_none_or(|span| span.entry != slot.entry)
            {
                self.spans.push_back(Span {
                    entry: slot.entry,
                    start: self.written,
                    end: None,
                    failure: None,
                    position_ms: if Some(slot.entry) == self.current {
                        self.position_ms
                    } else {
                        0
                    },
                    started: false,
                    output: self.stream.as_ref().and_then(|stream| {
                        let source_rate = self.stream_request.as_ref()?.1;
                        (source_rate != 0).then_some(OutputPath {
                            entry: slot.entry,
                            source_rate,
                            stream_rate: pipe.format.rate,
                            used_system_fallback: stream.fallback,
                        })
                    }),
                });
            }
            let available = (self.samples.len() - self.sample_cursor) / channels;
            for _ in 0..space.min(available) {
                let end = self.sample_cursor + channels;
                let frame = Frame::new(
                    self.generation,
                    self.written + 1,
                    &self.samples[self.sample_cursor..end],
                    norm,
                );
                if pipe.ring.push(frame).is_err() {
                    break;
                }
                self.sample_cursor = end;
                self.written += 1;
            }
            if self.decoder_finished && self.sample_cursor == self.samples.len() {
                if let Some(span) = self.spans.back_mut() {
                    span.end = Some(self.written);
                }
                self.pending.pop_front();
                self.decoder_finished = false;
            }
        }
        if let Some(pipe) = &self.pipe {
            let queued = self.written.saturating_sub(self.submitted);
            let primed = queued >= u64::from(pipe.format.rate / 40)
                || self.pending.is_empty()
                || self.spans.back().is_some_and(|span| span.end.is_some());
            if self.playing && primed {
                self.controls.playing.store(true, Ordering::Release);
            }
        }
    }

    fn decode_failed(&mut self, entry: EntryId, reason: UnavailableReason) {
        self.samples.clear();
        self.sample_cursor = 0;
        self.decoder_finished = false;
        if self.current == Some(entry) {
            self.flush();
            self.fail(reason);
        } else {
            self.pending.pop_front();
            if let Some(span) = self.spans.back_mut().filter(|span| span.entry == entry) {
                if span.start < self.written {
                    // Some audio from this occurrence is already queued. Let the
                    // listener hear it, then fail that occurrence at its boundary.
                    span.end = Some(self.written);
                    span.failure = Some(reason);
                    self.pending.clear();
                    return;
                }
                self.spans.pop_back();
            }
            if let Some(window) = &self.window {
                self.report(PlayerReport::Rejected {
                    rev: window.rev,
                    entry,
                    reason,
                });
            }
        }
    }

    fn observe(&mut self) {
        let Some(pipe) = &self.pipe else { return };
        let now = Instant::now();
        let submitted = pipe.progress.submitted.load(Ordering::Acquire);
        if submitted > self.submitted {
            self.submitted = submitted;
            let delay = Duration::from_nanos(pipe.progress.latency_ns.load(Ordering::Relaxed));
            self.latency.push_back((now + delay, submitted));
        }
        while self.latency.front().is_some_and(|(due, _)| *due <= now) {
            if let Some((_, played)) = self.latency.pop_front() {
                self.played = played;
            }
        }
        let rate = u64::from(pipe.format.rate);
        while let Some(span) = self.spans.front_mut() {
            let entry = span.entry;
            let frames = self
                .played
                .min(span.end.unwrap_or(u64::MAX))
                .saturating_sub(span.start);
            if frames > 0 {
                self.current = Some(entry);
                self.position_ms = span.position_ms.saturating_add(
                    (frames.saturating_mul(1000) / rate).min(u64::from(u32::MAX)) as u32,
                );
                if !span.started {
                    span.started = true;
                    if let Some(settings) = &self.output_settings {
                        settings.lock().unwrap().info.path = span.output;
                    }
                    self.last_position = span.start;
                    let _ = self.reports.send(PlayerReport::Started { entry });
                }
            }
            if span.end.is_some_and(|end| self.played >= end) && (frames > 0 || self.playing) {
                let failure = span.failure;
                self.spans.pop_front();
                if let Some(reason) = failure {
                    self.flush();
                    self.fail(reason);
                    break;
                }
                self.report(PlayerReport::Ended { entry });
            } else {
                break;
            }
        }
        let interval = rate * POSITION_INTERVAL.as_millis() as u64 / 1000;
        let intervals = self.played.saturating_sub(self.last_position) / interval;
        if self.playing
            && intervals > 0
            && let Some(span) = self.spans.front().filter(|span| span.started)
        {
            self.report(PlayerReport::Position {
                entry: span.entry,
                position_ms: self.position_ms,
            });
            self.last_position += intervals * interval;
        }
    }
}

pub(crate) fn volume(percent: u8, muted: bool) -> f32 {
    if muted {
        0.0
    } else {
        (f32::from(percent.min(100)) / 100.0).powi(3)
    }
}
