//! What Banana does with a Mac's output beyond cpal: hold a device for itself in the format of the file (exclusive mode),
//! and play at a chosen rate through the system's mixer.
//!
//! A Mac keeps the format an app gives a device, for every app and after that app has quit. So Banana always puts back the
//! format it found. A crash cannot, so before each change Banana writes the format it found to a small file and puts it back
//! from there at the next start.

use std::cell::Cell;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use coreaudio::audio_unit::audio_format::LinearPcmFlags;
use coreaudio::audio_unit::macos_helpers::{
    AliveListener, get_audio_device_ids, get_default_device_id, get_hogging_pid,
    get_supported_physical_stream_formats, set_device_physical_stream_format, toggle_hog_mode,
};
use coreaudio::audio_unit::render_callback::{Args, data::InterleavedBytes};
use coreaudio::audio_unit::{
    AudioUnit, Element, IOType, Sample, SampleFormat, Scope, StreamFormat,
};
use cpal::traits::{DeviceTrait, HostTrait};
use objc2_core_audio_types::AudioStreamBasicDescription;

use banana_playback::ExclusiveRefusal;

use crate::output::{Candidate, Controls, ExclusiveRender, Format, Pipe, Render};
use crate::pcm::PcmKind;

#[cfg(test)]
mod tests;

/// How long a device may take to open in exclusive mode before shared mode is used instead, as on Windows.
pub(crate) const OPEN_TIMEOUT: Duration = Duration::from_secs(5);
/// When to stop trying formats. A device that changes at the usual pace is then open, or has its old format back, within
/// [`OPEN_TIMEOUT`]. macOS gives each change up to two seconds, so a slow one can take longer: shared mode plays by then,
/// and the thread that opened the device gives it back.
const LAST_TRY: Duration = Duration::from_secs(1);
/// How long to wait for macOS to make a device the system default again once Banana no longer holds it.
const DEFAULT_RETURNS: Duration = Duration::from_secs(1);
/// How often Banana asks whether a device it plays through is still its own. macOS says nothing when it is not, and that may
/// be so after the Mac slept.
const ASK_HOLDER: Duration = Duration::from_secs(1);
/// How soon Banana asks again when another app has just taken the device that plays. macOS moves the system default away from
/// a device that an app takes, and the stream follows it, so the first answer may be of the moment before that.
const ASK_TAKER: Duration = Duration::from_millis(200);
/// How many times in a row macOS may not say who holds the device that plays before it counts as lost. Asked once a second,
/// so about five seconds: longer than the two that macOS gives a driver to change its format, and one unanswered question
/// must not cut the song. The stream is then opened again, in shared mode when macOS still does not answer.
const UNANSWERED: u32 = 5;
/// How long to go on asking who holds a device when macOS does not say, when it is taken and when it is given back. Short,
/// because the listener waits for the song or for Banana to quit.
const HOLDER_ANSWERS: Duration = Duration::from_millis(200);
/// How long quitting waits for the output to be given back. That is enough for a device that takes its old format at once,
/// but not always: at worst it takes 5.2 seconds ([`HOLDER_ANSWERS`], two tries of two seconds and [`DEFAULT_RETURNS`]).
/// When Banana ends before that, the note is still there and the next start puts the old format back.
pub(crate) const QUIT_WAIT: Duration = Duration::from_millis(2_500);
/// The owner macOS names for a device that no app holds.
const NOBODY: i32 = -1;

/// Taken while a device is opened in exclusive mode or repaired, so the two never change one device at the same time.
static OPENING: Mutex<()> = Mutex::new(());
/// Taken while the notes are read and written again.
static NOTES: Mutex<()> = Mutex::new(());

fn lock(mutex: &Mutex<()>) -> std::sync::MutexGuard<'_, ()> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The Mac's part of [`Controls`].
pub(crate) struct MacControls {
    /// macOS, or the made-up devices of a test.
    pub(crate) hal: Arc<dyn Hal>,
    /// The file that keeps the formats to put back (see [`Notes`]).
    pub(crate) notes: OnceLock<PathBuf>,
    /// Exclusive mode was asked for, so quitting waits until the device is given back.
    pub(crate) took: AtomicBool,
    /// The devices that did not take their old format back. Each is tried again at the next start and not before each song,
    /// because a try can take seconds.
    stuck: Mutex<Vec<String>>,
}

impl Default for MacControls {
    fn default() -> Self {
        Self {
            hal: Arc::new(System),
            notes: OnceLock::new(),
            took: AtomicBool::new(false),
            stuck: Mutex::default(),
        }
    }
}

/// The format a device sends to the hardware (`AudioStreamBasicDescription`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Physical {
    rate: f64,
    id: u32,
    flags: u32,
    packet_bytes: u32,
    packet_frames: u32,
    frame_bytes: u32,
    channels: u32,
    pub(crate) bits: u32,
}

impl PartialEq for Physical {
    /// A driver may say 47,999.99 Hz where 48,000 was asked for.
    fn eq(&self, other: &Self) -> bool {
        self.rate() == other.rate() && self.layout() == other.layout()
    }
}

impl From<AudioStreamBasicDescription> for Physical {
    fn from(from: AudioStreamBasicDescription) -> Self {
        Self {
            rate: from.mSampleRate,
            id: from.mFormatID,
            flags: from.mFormatFlags,
            packet_bytes: from.mBytesPerPacket,
            packet_frames: from.mFramesPerPacket,
            frame_bytes: from.mBytesPerFrame,
            channels: from.mChannelsPerFrame,
            bits: from.mBitsPerChannel,
        }
    }
}

impl From<Physical> for AudioStreamBasicDescription {
    fn from(from: Physical) -> Self {
        Self {
            mSampleRate: from.rate,
            mFormatID: from.id,
            mFormatFlags: from.flags,
            mBytesPerPacket: from.packet_bytes,
            mFramesPerPacket: from.packet_frames,
            mBytesPerFrame: from.frame_bytes,
            mChannelsPerFrame: from.channels,
            mBitsPerChannel: from.bits,
            mReserved: 0,
        }
    }
}

impl Physical {
    const PCM: u32 = u32::from_be_bytes(*b"lpcm");

    /// Hertz, rounded.
    pub(crate) fn rate(&self) -> u32 {
        self.rate.round() as u32
    }

    pub(crate) fn float(&self) -> bool {
        self.flags & LinearPcmFlags::IS_FLOAT.bits() != 0
    }

    fn layout(&self) -> [u32; 7] {
        [
            self.id,
            self.flags,
            self.packet_bytes,
            self.packet_frames,
            self.frame_bytes,
            self.channels,
            self.bits,
        ]
    }

    /// Whether this is the layout of `wanted`, whatever the rate. A format that macOS does not mix in ("non-mixable") is
    /// left out: with it the app has to write the hardware's own bytes.
    fn holds(&self, wanted: &Candidate, channels: u32) -> bool {
        let is = |flag: LinearPcmFlags| self.flags & flag.bits() != 0;
        self.id == Self::PCM
            && !is(LinearPcmFlags::IS_NON_MIXABLE)
            && !is(LinearPcmFlags::IS_NON_INTERLEAVED)
            && self.float() == wanted.float
            && (wanted.float || is(LinearPcmFlags::IS_SIGNED_INTEGER))
            && self.channels == channels
            && self.frame_bytes * 8 == u32::from(wanted.container_bits) * channels
            && self.bits == u32::from(wanted.valid_bits)
    }

    /// The samples Banana writes for this format, which macOS turns into it. Its mixer works in 32-bit float, which holds
    /// every value of 24 bits. For 16 bits Banana rounds the samples itself, so that it can dither them.
    fn kind(&self) -> PcmKind {
        if self.bits == 16 {
            PcmKind::I16
        } else {
            PcmKind::F32
        }
    }
}

/// A format a device offers, for the rates from `low` to `high`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Offer {
    format: Physical,
    low: f64,
    high: f64,
}

/// What Banana asks macOS about its devices. The tests put a made-up device behind it.
pub(crate) trait Hal: Send + Sync {
    /// The device cpal calls `id`, or the system default: its name in cpal and its number in macOS.
    fn find(&self, id: Option<&str>) -> Option<(String, u32)>;
    /// The number of the system default.
    fn default_device(&self) -> Option<u32>;
    fn is_default(&self, device: u32) -> bool;
    /// The process that holds the device for itself, or [`NOBODY`].
    fn holder(&self, device: u32) -> Option<i32>;
    /// Takes a free device, or gives back one that Banana holds. A device held by another app stays as it is.
    fn toggle(&self, device: u32);
    fn offers(&self, device: u32) -> Vec<Offer>;
    fn format(&self, device: u32) -> Option<Physical>;
    /// Gives the device another format and waits until it has it.
    fn set_format(&self, device: u32, format: Physical) -> bool;
    /// Starts a stream to the device, which has `format` by now.
    fn play(
        &self,
        device: u32,
        format: &Physical,
        controls: &Arc<Controls>,
    ) -> Option<(MacStream, Pipe)>;
}

/// macOS itself.
pub(crate) struct System;

impl Hal for System {
    fn find(&self, id: Option<&str>) -> Option<(String, u32)> {
        // A device that is plugged in between the two lists would shift one of them.
        (0..3).find_map(|_| {
            let numbers = get_audio_device_ids().ok()?;
            let names: Vec<_> = cpal::default_host()
                .devices()
                .ok()?
                .map(|device| device.id().ok().map(|id| id.to_string()))
                .collect();
            let default = get_default_device_id(false);
            (get_audio_device_ids().ok()? == numbers)
                .then(|| pick(&numbers, &names, id, default))
                .flatten()
        })
    }

    fn default_device(&self) -> Option<u32> {
        get_default_device_id(false)
    }

    fn is_default(&self, device: u32) -> bool {
        self.default_device() == Some(device)
    }

    fn holder(&self, device: u32) -> Option<i32> {
        // A test must not end another way because an app holds an output of the Mac it runs on.
        if cfg!(test) {
            return None;
        }
        get_hogging_pid(device).ok()
    }

    fn toggle(&self, device: u32) {
        let _ = toggle_hog_mode(device);
    }

    fn offers(&self, device: u32) -> Vec<Offer> {
        get_supported_physical_stream_formats(device)
            .unwrap_or_default()
            .into_iter()
            .map(|offer| Offer {
                format: offer.mFormat.into(),
                low: offer.mSampleRateRange.mMinimum,
                high: offer.mSampleRateRange.mMaximum,
            })
            .collect()
    }

    fn format(&self, device: u32) -> Option<Physical> {
        // `coreaudio-rs` changes this format but does not read it. An output unit passes the question on to its device.
        unit_on(Some(device))?
            .get_property::<AudioStreamBasicDescription>(
                u32::from_be_bytes(*b"pft "),
                Scope::Global,
                Element::Output,
            )
            .ok()
            .map(Physical::from)
    }

    fn set_format(&self, device: u32, format: Physical) -> bool {
        set_device_physical_stream_format(device, format.into()).is_ok()
    }

    fn play(
        &self,
        device: u32,
        format: &Physical,
        controls: &Arc<Controls>,
    ) -> Option<(MacStream, Pipe)> {
        let layout = Format::new(format.rate(), usize::try_from(format.channels).ok()?)?;
        MacStream::start(Some(device), layout, format.kind(), false, controls)
    }
}

/// The device called `id`, or `default`, from the numbers macOS lists and the names cpal gives the same list.
fn pick(
    numbers: &[u32],
    names: &[Option<String>],
    id: Option<&str>,
    default: Option<u32>,
) -> Option<(String, u32)> {
    if numbers.len() != names.len() {
        return None;
    }
    numbers.iter().zip(names).find_map(|(&number, name)| {
        let name = name.as_deref()?;
        let wanted = match id {
            Some(id) => name == id,
            None => default == Some(number),
        };
        wanted.then(|| (name.to_owned(), number))
    })
}

/// The format of one device before Banana changed it.
#[derive(Clone, Debug, PartialEq)]
struct Note {
    device: String,
    original: Physical,
    /// Every format Banana gave the device since, the last one also while the device may not have it yet. A crash between
    /// the note and the change leaves the one before.
    given: Vec<Physical>,
}

/// The file with a [`Note`] for every device whose format Banana has changed and not put back. It is gone when there is
/// nothing to put back.
#[derive(Clone, Copy)]
struct Notes<'a>(&'a Path);

impl Notes<'_> {
    fn read(self) -> Vec<Note> {
        let text = fs::read_to_string(self.0).unwrap_or_default();
        text.lines().filter_map(Note::parse).collect()
    }

    /// Where the file is written before it is moved to its place.
    fn unfinished(self) -> PathBuf {
        self.0.with_extension("new")
    }

    /// Deletes what a crash while writing left behind. It has the ID of a device in it and is never read.
    fn drop_unfinished(self) {
        let _writing = lock(&NOTES);
        let _ = fs::remove_file(self.unfinished());
    }

    /// Changes the note of `device`; None removes it. False when the file could not be written.
    fn put(self, device: &str, note: Option<Note>) -> bool {
        let _writing = lock(&NOTES);
        let mut notes = self.read();
        notes.retain(|note| note.device != device);
        notes.extend(note);
        if notes.is_empty() {
            return match fs::remove_file(self.0) {
                Ok(()) => true,
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            };
        }
        let text: String = notes.iter().map(Note::line).collect();
        // Written beside the file and moved over it, so a crash leaves the old notes or the new ones.
        let beside = self.unfinished();
        let write = || {
            let mut file = fs::File::create(&beside)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            fs::rename(&beside, self.0)
        };
        let written = write().is_ok();
        if !written {
            let _ = fs::remove_file(&beside);
        }
        written
    }
}

impl Note {
    /// How many formats were given, the original, those formats and the device, separated by spaces. The name comes last
    /// because it may have spaces in it.
    fn line(&self) -> String {
        let mut line = format!("{} ", self.given.len());
        for format in std::iter::once(&self.original).chain(&self.given) {
            line += &format!("{} ", format.rate);
            for part in format.layout() {
                line += &format!("{part} ");
            }
        }
        line + &self.device + "\n"
    }

    fn parse(line: &str) -> Option<Self> {
        let (count, rest) = line.split_once(' ')?;
        let count: usize = count.parse().ok()?;
        // A format has eight parts.
        let mut parts = rest.splitn(count.checked_add(1)?.checked_mul(8)?.checked_add(1)?, ' ');
        let mut format = || {
            let rate = parts.next()?.parse().ok()?;
            let mut part = || parts.next()?.parse::<u32>().ok();
            Some(Physical {
                rate,
                id: part()?,
                flags: part()?,
                packet_bytes: part()?,
                packet_frames: part()?,
                frame_bytes: part()?,
                channels: part()?,
                bits: part()?,
            })
        };
        let original = format()?;
        let given = (0..count).map(|_| format()).collect::<Option<_>>()?;
        Some(Self {
            device: parts.next()?.to_owned(),
            original,
            given,
        })
    }
}

/// Puts back the formats that a crash, or a device pulled out while it played, left changed. A device that is not here or
/// is held by an app keeps its note for the next time. One that no longer has a format Banana gave it was changed since, by
/// its owner or by a restart, and is left alone. One that does not take its old format is added to `stuck`, and the devices
/// in there are passed over. A device leaves it with its note: it got its old format back after a later song.
fn put_back(hal: &dyn Hal, notes: Notes<'_>, stuck: &mut Vec<String>) {
    let notes_left = notes.read();
    stuck.retain(|device| notes_left.iter().any(|note| note.device == *device));
    for note in notes_left {
        if stuck.contains(&note.device) {
            continue;
        }
        let Some((_, device)) = hal.find(Some(&note.device)) else {
            continue;
        };
        if hal.holder(device) != Some(NOBODY) {
            continue;
        }
        let Some(now) = hal.format(device) else {
            continue;
        };
        if !note.given.contains(&now) || hal.set_format(device, note.original) {
            notes.put(&note.device, None);
        } else {
            stuck.push(note.device);
        }
    }
}

/// What Banana does about the notes when it starts: it drops an unfinished file and puts back what a crash left.
pub(crate) fn at_start(controls: &Controls) {
    if let Some(path) = controls.mac.notes.get() {
        Notes(path).drop_unfinished();
    }
    repair(controls);
}

/// [`put_back`] for the real devices, when none is being opened.
pub(crate) fn repair(controls: &Controls) {
    let Some(path) = controls.mac.notes.get() else {
        return;
    };
    let _opening = match OPENING.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(guard)) => guard.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    let mut stuck = controls
        .mac
        .stuck
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    put_back(&*controls.mac.hal, Notes(path), &mut stuck);
}

fn own() -> i32 {
    i32::try_from(std::process::id()).unwrap_or(0)
}

/// Whether an app other than Banana holds the device for itself. When macOS does not say, it counts as free.
fn another_app_holds(hal: &dyn Hal, device: u32) -> bool {
    hal.holder(device)
        .is_some_and(|holder| holder != NOBODY && holder != own())
}

/// Whether another app holds the device `id`, or the system default, for itself. Windows refuses a stream on such a device.
/// macOS opens one all the same, so Banana asks first. The question only reads: it takes nothing and starts no device.
pub(crate) fn output_busy(hal: &dyn Hal, id: Option<&str>) -> bool {
    let device = match id {
        Some(id) => hal.find(Some(id)).map(|(_, device)| device),
        None => hal.default_device(),
    };
    device.is_some_and(|device| another_app_holds(hal, device))
}

/// Notices that another app takes the device a shared stream plays on. Windows ends the stream then, and macOS says nothing.
pub(crate) struct Watch {
    hal: Arc<dyn Hal>,
    /// None for the system default, which the stream follows.
    device: Option<u32>,
    /// When macOS was last asked who holds the device.
    asked: Cell<Instant>,
    /// The last answer was another app.
    seen: Cell<bool>,
}

impl Watch {
    /// None when the device `id` is gone by now. The stream says that itself.
    pub(crate) fn new(controls: &Controls, id: Option<&str>) -> Option<Self> {
        let hal = controls.mac.hal.clone();
        let device = match id {
            Some(id) => Some(hal.find(Some(id))?.1),
            None => None,
        };
        Some(Self {
            hal,
            device,
            asked: Cell::new(Instant::now()),
            seen: Cell::new(false),
        })
    }

    /// Whether another app holds the device, by two answers in a row.
    pub(crate) fn taken(&self) -> bool {
        let wait = if self.seen.get() {
            ASK_TAKER
        } else {
            ASK_HOLDER
        };
        if self.asked.get().elapsed() < wait {
            return false;
        }
        self.asked.set(Instant::now());
        let device = self.device.or_else(|| self.hal.default_device());
        let taken = device.is_some_and(|device| another_app_holds(&*self.hal, device));
        self.seen.replace(taken) && taken
    }
}

/// Who holds the device, asked again for a moment when macOS does not say. Banana may hold it then, and must neither forget
/// that nor toggle a device whose holder it does not know: that could take it instead of giving it back.
fn holder_soon(hal: &dyn Hal, device: u32) -> Option<i32> {
    let since = Instant::now();
    loop {
        let holder = hal.holder(device);
        if holder.is_some() || since.elapsed() >= HOLDER_ANSWERS {
            return holder;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// A device that Banana holds for itself. Dropped, it gets its format back and is free again.
struct Held {
    hal: Arc<dyn Hal>,
    notes: PathBuf,
    name: String,
    device: u32,
    original: Physical,
    /// The formats Banana gave the device since it had the original one (see [`Note`]).
    given: Vec<Physical>,
    was_default: bool,
    /// When macOS was last asked who holds the device.
    asked: Cell<Instant>,
    /// How many times in a row it did not say.
    unanswered: Cell<u32>,
}

impl Held {
    /// Gives the device `format`, with a note first. Nothing changes when the note cannot be written.
    fn change(&mut self, format: Physical) -> Result<bool, ExclusiveRefusal> {
        if self.hal.format(self.device) == Some(format) {
            return Ok(true);
        }
        if format != self.original {
            if !self.given.contains(&format) {
                self.given.push(format);
            }
            let note = Note {
                device: self.name.clone(),
                original: self.original,
                given: self.given.clone(),
            };
            if !Notes(&self.notes).put(&self.name, Some(note)) {
                return Err(ExclusiveRefusal::Failed);
            }
        }
        Ok(self.hal.set_format(self.device, format))
    }

    /// Whether macOS names another holder or none, or has not named one for [`UNANSWERED`] questions in a row. It is asked
    /// once a second, and an unanswered question is not repeated before that: the thread that feeds the song waits here.
    fn lost(&self) -> bool {
        if self.asked.get().elapsed() < ASK_HOLDER {
            return false;
        }
        self.asked.set(Instant::now());
        if let Some(holder) = self.hal.holder(self.device) {
            self.unanswered.set(0);
            return holder != own();
        }
        self.unanswered.set(self.unanswered.get() + 1);
        self.unanswered.get() >= UNANSWERED
    }

    /// Gives the device its old format. A driver that is busy may refuse the first time.
    fn restore(&self) -> bool {
        (0..2).any(|_| self.hal.set_format(self.device, self.original))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let holder = holder_soon(&*self.hal, self.device);
        let ours = holder == Some(own());
        let now = self.hal.format(self.device);
        // Nobody else can change a device that Banana holds. One it lost may have been changed by someone since, and one that
        // another app holds now is left to that app. Then the note stays.
        let back = match now {
            None => false,
            Some(now) if now == self.original => true,
            Some(_) if ours => self.restore(),
            Some(now) if self.given.contains(&now) => holder == Some(NOBODY) && self.restore(),
            Some(_) => true,
        };
        if back {
            Notes(&self.notes).put(&self.name, None);
        }
        if !ours {
            return;
        }
        self.hal.toggle(self.device);
        // macOS moves the system default to another device while an app holds this one. The next song may open right away,
        // and would play there.
        if self.was_default {
            let since = Instant::now();
            while !self.hal.is_default(self.device) && since.elapsed() < DEFAULT_RETURNS {
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// The formats of `offers` to try, best first, with the rate of each filled in.
fn tries(wanted: &[Candidate], offers: &[Offer], channels: u32) -> Vec<Physical> {
    wanted
        .iter()
        .filter_map(|wanted| {
            let rate = f64::from(wanted.rate);
            offers
                .iter()
                .find(|offer| {
                    offer.format.holds(wanted, channels)
                        && ((offer.low..=offer.high).contains(&rate)
                            || offer.format.rate() == wanted.rate)
                })
                .map(|offer| Physical {
                    rate,
                    ..offer.format
                })
        })
        .collect()
}

/// Takes the device for Banana alone, in the first format of `wanted` that it accepts and `start` can play through.
/// `wanted` is told the device's own rate. On a refusal the device is as it was.
fn take<T>(
    hal: &Arc<dyn Hal>,
    notes: &Path,
    id: Option<&str>,
    wanted: impl FnOnce(u32) -> Vec<Candidate>,
    mut start: impl FnMut(u32, &Physical) -> Option<T>,
) -> Result<(T, Physical, Held), ExclusiveRefusal> {
    let since = Instant::now();
    let (name, device) = hal.find(id).ok_or(ExclusiveRefusal::Failed)?;
    if name.chars().any(char::is_control) {
        return Err(ExclusiveRefusal::Failed);
    }
    let taken = |holder| match holder {
        Some(holder) if holder == own() => Ok(true),
        Some(NOBODY) => Ok(false),
        Some(_) => Err(ExclusiveRefusal::InUse),
        None => Err(ExclusiveRefusal::Failed),
    };
    let already = taken(hal.holder(device))?;
    let now = hal.format(device).ok_or(ExclusiveRefusal::Failed)?;
    let formats = tries(&wanted(now.rate()), &hal.offers(device), now.channels);
    if formats.is_empty() {
        return Err(ExclusiveRefusal::NoFormat);
    }
    // A note still here is of a format that could not be put back. What it calls the original is what the device had.
    let (original, given) = Notes(notes)
        .read()
        .into_iter()
        .find(|note| note.device == name && note.given.contains(&now))
        .map_or((now, Vec::new()), |note| (note.original, note.given));
    let was_default = hal.is_default(device);
    if !already {
        hal.toggle(device);
    }
    if !taken(holder_soon(&**hal, device))? {
        return Err(ExclusiveRefusal::Failed);
    }
    let mut held = Held {
        hal: hal.clone(),
        notes: notes.to_owned(),
        name,
        device,
        original,
        given,
        was_default,
        asked: Cell::new(since),
        unanswered: Cell::new(0),
    };
    let mut refusal = ExclusiveRefusal::NoFormat;
    for format in formats {
        if since.elapsed() > LAST_TRY {
            return Err(ExclusiveRefusal::Failed);
        }
        if !held.change(format)? {
            continue;
        }
        if let Some(playing) = start(device, &format) {
            return Ok((playing, format, held));
        }
        refusal = ExclusiveRefusal::Failed;
    }
    Err(refusal)
}

/// An output unit on `device`, or on the system default, which it then follows. It is not ready to play yet.
fn unit_on(device: Option<u32>) -> Option<AudioUnit> {
    /// `kAudioOutputUnitProperty_CurrentDevice`.
    const CURRENT_DEVICE: u32 = 2_000;
    let Some(device) = device else {
        return AudioUnit::new_uninitialized(IOType::DefaultOutput).ok();
    };
    let mut unit = AudioUnit::new_uninitialized(IOType::HalOutput).ok()?;
    unit.set_property(
        CURRENT_DEVICE,
        Scope::Global,
        Element::Output,
        Some(&device),
    )
    .ok()?;
    Some(unit)
}

/// The time from the callback to the sound: the device's buffer, its latency and its safety offset. One it does not tell
/// counts as none.
fn latency(unit: &AudioUnit) -> Duration {
    let frames: u32 = [b"fsiz", b"ltnc", b"saft"]
        .into_iter()
        .filter_map(|name| {
            unit.get_property::<u32>(u32::from_be_bytes(*name), Scope::Output, Element::Output)
                .ok()
        })
        .sum();
    let rate = unit
        .stream_format(Scope::Output, Element::Output)
        .map_or(0.0, |format| format.sample_rate);
    if rate >= 8_000.0 {
        Duration::from_secs_f64((f64::from(frames) / rate).min(1.0))
    } else {
        Duration::ZERO
    }
}

fn feed<S: Sample + 'static>(
    unit: &mut AudioUnit,
    mut render: ExclusiveRender,
    latency: Duration,
) -> Option<()> {
    unit.set_render_callback(move |args: Args<InterleavedBytes<S>>| {
        render.fill(args.data.buffer, latency);
        Ok(())
    })
    .ok()
}

/// A stream of Banana's own to a Mac's device.
pub(crate) struct MacStream {
    // Dropped in this order: the device plays nothing any more when it gets its format back.
    unit: AudioUnit,
    /// Says when the device is gone. None for the system default, which the unit follows.
    alive: Option<Box<AliveListener>>,
    held: Option<Held>,
}

impl MacStream {
    /// Plays samples of `kind` in `format`. macOS turns them into what the device runs at, and the device keeps its rate.
    /// With `rest` the device does not start yet.
    fn start(
        device: Option<u32>,
        format: Format,
        kind: PcmKind,
        rest: bool,
        controls: &Arc<Controls>,
    ) -> Option<(Self, Pipe)> {
        let mut unit = unit_on(device)?;
        let (sample_format, flags) = match kind {
            PcmKind::I16 => (SampleFormat::I16, LinearPcmFlags::IS_SIGNED_INTEGER),
            _ => (SampleFormat::F32, LinearPcmFlags::IS_FLOAT),
        };
        let layout = StreamFormat {
            sample_rate: f64::from(format.rate),
            sample_format,
            flags: flags | LinearPcmFlags::IS_PACKED,
            channels: u32::try_from(format.channels).ok()?,
        };
        unit.set_stream_format(layout, Scope::Input, Element::Output)
            .ok()?;
        unit.initialize().ok()?;
        let latency = latency(&unit);
        let (render, pipe) = Render::new(format, controls.clone());
        let render = ExclusiveRender::new(render, kind);
        match kind {
            PcmKind::I16 => feed::<i16>(&mut unit, render, latency)?,
            _ => feed::<f32>(&mut unit, render, latency)?,
        }
        let alive = match device {
            Some(device) => {
                // macOS keeps the listener's address, so it must not move once it is registered.
                let mut alive = Box::new(AliveListener::new(device));
                alive.register().ok()?;
                Some(alive)
            }
            None => None,
        };
        let mut stream = Self {
            unit,
            alive,
            held: None,
        };
        (rest || stream.run(true)).then_some((stream, pipe))
    }

    /// The device is gone, or it was held for Banana alone and no longer is. The next stream then asks for it again, and
    /// says why when another app has it.
    pub(crate) fn failed(&self) -> bool {
        self.alive.as_ref().is_some_and(|alive| !alive.is_alive())
            || self.held.as_ref().is_some_and(Held::lost)
    }

    /// Starts the device or stops it. False when it did not do so.
    pub(crate) fn run(&mut self, run: bool) -> bool {
        if run {
            self.unit.start().is_ok()
        } else {
            self.unit.stop().is_ok()
        }
    }
}

/// Opens the device for Banana alone, in the first format of `wanted` that it takes. It runs on a thread of its own because
/// a driver can hang: one that answers after [`OPEN_TIMEOUT`] gets its format back at once.
pub(crate) fn open_exclusive(
    id: Option<&str>,
    wanted: impl FnOnce(u32) -> Vec<Candidate> + Send + 'static,
    controls: &Arc<Controls>,
) -> Result<(MacStream, Pipe, Physical), ExclusiveRefusal> {
    // Without a place for the note a crash would leave the device changed.
    let notes = controls.mac.notes.get().ok_or(ExclusiveRefusal::Failed)?;
    controls.mac.took.store(true, Ordering::Release);
    let (id, notes, controls) = (id.map(str::to_owned), notes.clone(), controls.clone());
    in_time(OPEN_TIMEOUT, move || {
        let hal = &controls.mac.hal;
        let play = |device: u32, format: &Physical| hal.play(device, format, &controls);
        let ((mut stream, pipe), format, held) = take(hal, &notes, id.as_deref(), wanted, play)?;
        stream.held = Some(held);
        Ok((stream, pipe, format))
    })
}

/// Runs `open` on its own thread and waits this long for it. What it opens later is dropped there.
fn in_time<T: Send + 'static>(
    limit: Duration,
    open: impl FnOnce() -> Result<T, ExclusiveRefusal> + Send + 'static,
) -> Result<T, ExclusiveRefusal> {
    let (send, opened) = std::sync::mpsc::channel();
    let given_up = Arc::new(AtomicBool::new(false));
    let too_late = given_up.clone();
    let spawned = thread::Builder::new()
        .name("banana-exclusive".into())
        .spawn(move || {
            // Held until a late answer has been dropped.
            let _opening = lock(&OPENING);
            // It waited behind another one for so long that nobody wants it any more. The device may be playing by now.
            if !too_late.load(Ordering::Acquire) {
                drop(send.send(open()));
            }
        });
    if spawned.is_err() {
        return Err(ExclusiveRefusal::Failed);
    }
    opened.recv_timeout(limit).unwrap_or_else(|_| {
        given_up.store(true, Ordering::Release);
        Err(ExclusiveRefusal::Failed)
    })
}

/// Opens a shared stream at a rate the listener chose. macOS converts it to the rate the device has.
pub(crate) fn open_at(
    id: Option<&str>,
    rate: u32,
    rest: bool,
    controls: &Arc<Controls>,
) -> Option<(MacStream, Pipe)> {
    let device = match id {
        Some(id) => Some(System.find(Some(id))?.1),
        None => None,
    };
    let channels = unit_on(device)?
        .stream_format(Scope::Output, Element::Output)
        .ok()?
        .channels;
    let format = Format::new(rate, usize::try_from(channels).ok()?)?;
    MacStream::start(device, format, PcmKind::F32, rest, controls)
}
