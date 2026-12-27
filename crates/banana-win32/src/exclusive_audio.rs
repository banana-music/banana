//! WASAPI exclusive-mode output for local playback.
//!
//! In shared mode every app's sound goes through the Windows audio engine, which mixes it and converts it to the device
//! format in floating point. In exclusive mode one app talks to the device driver directly, so the samples arrive as they
//! were sent: this is what makes bit-perfect playback possible. Windows can refuse it (the device's "Allow applications to
//! take exclusive control" box is off, another app already has the device, or the device takes none of the formats
//! offered); the caller then falls back to shared mode and says why.
//!
//! Every COM object lives on the one thread that renders the stream, so nothing here crosses threads except the
//! caller's render closure, a stop flag and a failure flag.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, RPC_E_CHANGED_MODE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED,
    AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED, AUDCLNT_E_UNSUPPORTED_FORMAT,
    AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioClient,
    IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, eConsole, eRender,
};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{HRESULT, HSTRING, PCWSTR, w};

/// HRESULT_FROM_WIN32(ERROR_NOT_FOUND): the endpoint id names no device.
const E_NOTFOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);
/// How long one wait for the device's next request may take before it counts as a missed beat.
const BEAT_WAIT_MS: u32 = 200;
/// Missed beats in a row after which the device is taken to be gone (two seconds).
const MISSED_BEATS: u32 = 10;

/// A sample layout the device can be asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExclusiveFormat {
    pub rate: u32,
    pub channels: u16,
    /// Which speakers the channels are, as in `WAVEFORMATEXTENSIBLE`.
    pub channel_mask: u32,
    /// Bits each sample takes in memory: 16, 24 or 32.
    pub container_bits: u16,
    /// Bits of each sample that carry sound. 24 in a 32-bit container is the common "24-bit" layout.
    pub valid_bits: u16,
    /// 32-bit floating point rather than integers.
    pub float: bool,
}

impl ExclusiveFormat {
    pub fn bytes_per_frame(&self) -> usize {
        usize::from(self.channels) * usize::from(self.container_bits / 8)
    }

    fn wave(&self) -> WAVEFORMATEXTENSIBLE {
        let block = self.channels * (self.container_bits / 8);
        WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                nChannels: self.channels,
                nSamplesPerSec: self.rate,
                nAvgBytesPerSec: self.rate * u32::from(block),
                nBlockAlign: block,
                wBitsPerSample: self.container_bits,
                cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 {
                wValidBitsPerSample: self.valid_bits,
            },
            dwChannelMask: self.channel_mask,
            SubFormat: if self.float {
                KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
            } else {
                KSDATAFORMAT_SUBTYPE_PCM
            },
        }
    }
}

/// The device's own shared-mode format: its rate, and its speaker layout, which exclusive mode keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceMix {
    pub rate: u32,
    pub channels: u16,
    pub channel_mask: u32,
}

/// Why exclusive mode could not be had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExclusiveError {
    /// The device's "Allow applications to take exclusive control" setting is off.
    NotAllowed,
    /// Another app holds the device in exclusive mode.
    InUse,
    /// The device took none of the formats offered.
    NoFormat,
    /// The device is not there.
    DeviceMissing,
    /// Anything else, including a device that did not answer in time.
    Failed,
}

fn refusal(code: HRESULT) -> ExclusiveError {
    match code {
        AUDCLNT_E_DEVICE_IN_USE => ExclusiveError::InUse,
        AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED => ExclusiveError::NotAllowed,
        AUDCLNT_E_UNSUPPORTED_FORMAT => ExclusiveError::NoFormat,
        AUDCLNT_E_DEVICE_INVALIDATED | E_NOTFOUND => ExclusiveError::DeviceMissing,
        _ => ExclusiveError::Failed,
    }
}

/// Fills one device buffer: the bytes in the stream's format, and how long until they are heard.
pub type ExclusiveRender = Box<dyn FnMut(&mut [u8], Duration) + Send>;

/// A running exclusive-mode stream. Dropping it stops the stream and gives the device back to Windows.
pub struct ExclusiveOutput {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    format: ExclusiveFormat,
}

impl fmt::Debug for ExclusiveOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExclusiveOutput")
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl ExclusiveOutput {
    /// The format the device accepted.
    pub fn format(&self) -> ExclusiveFormat {
        self.format
    }
}

impl Drop for ExclusiveOutput {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // The render thread checks the flag at least every BEAT_WAIT_MS.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The answer of the opening thread, handed over under one lock so that the caller's timeout and a late answer cannot
/// cross: either the caller takes the answer, or the thread learns it was given up and starts nothing.
struct Reply<T> {
    abandoned: Arc<Mutex<bool>>,
    send: mpsc::Sender<T>,
}

struct Waiter<T> {
    abandoned: Arc<Mutex<bool>>,
    receive: mpsc::Receiver<T>,
}

fn handoff<T>() -> (Reply<T>, Waiter<T>) {
    let abandoned = Arc::new(Mutex::new(false));
    let (send, receive) = mpsc::channel();
    (
        Reply {
            abandoned: abandoned.clone(),
            send,
        },
        Waiter { abandoned, receive },
    )
}

impl<T> Reply<T> {
    fn abandoned(&self) -> bool {
        *self
            .abandoned
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Hands `answer` over, unless the caller gave up. False when it did.
    fn deliver(&self, answer: T) -> bool {
        let abandoned = self
            .abandoned
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        !*abandoned && self.send.send(answer).is_ok()
    }

    /// Like `deliver`, but makes the answer while holding the lock, so whatever `make` does (starting the device) happens
    /// only when the caller is still waiting, and the caller then takes exactly what it did. Nothing runs when it gave up.
    fn deliver_with(&self, make: impl FnOnce() -> T) -> bool {
        let abandoned = self
            .abandoned
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        !*abandoned && self.send.send(make()).is_ok()
    }
}

/// Starts the opened stream and hands the outcome over in one step. A start that fails becomes an ordinary refusal, so
/// the caller falls back to shared mode instead of holding a stream that never plays. True when the stream started and
/// the caller has it.
fn start_and_hand_over(
    reply: &Reply<Result<ExclusiveFormat, ExclusiveError>>,
    format: ExclusiveFormat,
    start: impl FnOnce() -> Result<(), ()>,
) -> bool {
    let mut started = false;
    let handed = reply.deliver_with(|| match start() {
        Ok(()) => {
            started = true;
            Ok(format)
        }
        Err(()) => Err(ExclusiveError::Failed),
    });
    handed && started
}

impl<T> Waiter<T> {
    /// The answer, or None after `timeout`, from which point the thread is told it was given up.
    fn wait(&self, timeout: Duration) -> Option<T> {
        if let Ok(answer) = self.receive.recv_timeout(timeout) {
            return Some(answer);
        }
        let mut abandoned = self
            .abandoned
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // An answer handed over while the lock was being taken still counts.
        if let Ok(answer) = self.receive.try_recv() {
            return Some(answer);
        }
        *abandoned = true;
        None
    }
}

/// Opens `endpoint` (a Windows audio endpoint id; None for the default output) in exclusive mode.
///
/// `choose` gets the device's own layout and lists the formats to offer, best first; the first one the device takes is
/// used. `make_render` then builds the closure that fills each buffer in that format. `failed` is raised when the stream
/// stops working after it started, for example when the device is unplugged. Waits at most `timeout` for the driver.
pub fn open_exclusive(
    endpoint: Option<String>,
    choose: impl FnOnce(DeviceMix) -> Vec<ExclusiveFormat> + Send + 'static,
    make_render: impl FnOnce(ExclusiveFormat) -> ExclusiveRender + Send + 'static,
    failed: Arc<AtomicBool>,
    timeout: Duration,
) -> Result<ExclusiveOutput, ExclusiveError> {
    let stop = Arc::new(AtomicBool::new(false));
    let (reply, waiter) = handoff();
    let thread_stop = stop.clone();
    let thread = thread::Builder::new()
        .name("banana-exclusive".into())
        .spawn(move || {
            let Some(_com) = Com::init() else {
                reply.deliver(Err(ExclusiveError::Failed));
                return;
            };
            let result = Stream::open(endpoint.as_deref(), choose);
            // A driver that answered after the caller gave up must not keep or start the device: the caller may
            // already be playing in shared mode on it. Returning drops the stream, which gives the device back.
            if reply.abandoned() {
                return;
            }
            match result {
                Ok(stream) => {
                    let format = stream.format;
                    let mut render = make_render(format);
                    if stream.fill(&mut render).is_err() {
                        reply.deliver(Err(ExclusiveError::Failed));
                        return;
                    }
                    // Returning drops the stream, which stops it and gives the device back.
                    if !start_and_hand_over(&reply, format, || stream.start()) {
                        return;
                    }
                    stream.run(render, &thread_stop, &failed);
                }
                Err(error) => {
                    reply.deliver(Err(error));
                }
            }
        })
        .map_err(|_| ExclusiveError::Failed)?;
    let Some(answer) = waiter.wait(timeout) else {
        // The thread ends once the driver call returns, without starting anything.
        stop.store(true, Ordering::Release);
        return Err(ExclusiveError::Failed);
    };
    match answer {
        Ok(format) => Ok(ExclusiveOutput {
            stop,
            thread: Some(thread),
            format,
        }),
        Err(error) => {
            let _ = thread.join();
            Err(error)
        }
    }
}

/// Asks the device which of `formats` it would take in exclusive mode, without opening a stream: nothing is taken from
/// other apps. For diagnostics and hardware checks.
pub fn probe_exclusive(
    endpoint: Option<&str>,
    formats: impl FnOnce(DeviceMix) -> Vec<ExclusiveFormat>,
) -> Result<(DeviceMix, Vec<(ExclusiveFormat, bool)>), ExclusiveError> {
    let _com = Com::init().ok_or(ExclusiveError::Failed)?;
    let (_, client) = activate(endpoint)?;
    let mix = mix_format(&client)?;
    let checked = formats(mix)
        .into_iter()
        .map(|format| (format, supported(&client, &format) == Ok(true)))
        .collect();
    Ok((mix, checked))
}

/// COM for the current thread, released when dropped if this call initialised it.
pub(crate) struct Com(bool);

impl Com {
    #[allow(unsafe_code)]
    pub(crate) fn init() -> Option<Self> {
        // SAFETY: no reserved pointer; the matching CoUninitialize runs in Drop on this same thread.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result.is_ok() {
            Some(Self(true))
        } else if result == RPC_E_CHANGED_MODE {
            // COM was already set up on this thread in another apartment; WASAPI and the picture codecs work in either.
            Some(Self(false))
        } else {
            None
        }
    }
}

impl Drop for Com {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful CoInitializeEx in `init`, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// An auto-reset event the driver signals when it wants the next buffer.
struct Event(HANDLE);

impl Event {
    #[allow(unsafe_code)]
    fn new() -> Result<Self, ExclusiveError> {
        // SAFETY: no attributes and no name: a private auto-reset event, closed in Drop.
        unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .map(Self)
            .map_err(|_| ExclusiveError::Failed)
    }
}

impl Drop for Event {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateEventW and is closed once, here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[allow(unsafe_code)]
fn activate(endpoint: Option<&str>) -> Result<(IMMDevice, IAudioClient), ExclusiveError> {
    // SAFETY: COM is initialised on this thread; the enumerator is a plain in-process COM object.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|_| ExclusiveError::Failed)?;
    // SAFETY: the id is a valid wide string that outlives the call; the default lookup takes no pointers.
    let device = unsafe {
        match endpoint {
            Some(id) => enumerator.GetDevice(&HSTRING::from(id)),
            None => enumerator.GetDefaultAudioEndpoint(eRender, eConsole),
        }
    }
    .map_err(|_| ExclusiveError::DeviceMissing)?;
    let client = activate_client(&device)?;
    Ok((device, client))
}

#[allow(unsafe_code)]
fn activate_client(device: &IMMDevice) -> Result<IAudioClient, ExclusiveError> {
    // SAFETY: no activation parameters; the device is a live IMMDevice.
    unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }
        .map_err(|error| refusal(error.code()))
}

/// A speaker layout for a channel count, for a mix format that does not name its own.
fn default_mask(channels: u16) -> u32 {
    match channels {
        1 => 0x4,   // front centre
        2 => 0x3,   // front left and right
        4 => 0x33,  // quad
        6 => 0x3F,  // 5.1
        8 => 0x63F, // 7.1
        _ => 0,
    }
}

#[allow(unsafe_code)]
fn mix_format(client: &IAudioClient) -> Result<DeviceMix, ExclusiveError> {
    // SAFETY: the client is activated; the returned block is freed below with CoTaskMemFree.
    let pointer = unsafe { client.GetMixFormat() }.map_err(|error| refusal(error.code()))?;
    if pointer.is_null() {
        return Err(ExclusiveError::Failed);
    }
    // SAFETY: GetMixFormat returns a valid WAVEFORMATEX; read_unaligned copies the packed struct out.
    let format = unsafe { pointer.read_unaligned() };
    let extensible = format.wFormatTag == WAVE_FORMAT_EXTENSIBLE as u16
        && usize::from(format.cbSize)
            >= size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>();
    let channel_mask = if extensible {
        // SAFETY: the tag and cbSize say the block is a whole WAVEFORMATEXTENSIBLE.
        unsafe { pointer.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() }.dwChannelMask
    } else {
        default_mask(format.nChannels)
    };
    // SAFETY: the block came from GetMixFormat, which allocates it with the COM allocator, and is freed once.
    unsafe { CoTaskMemFree(Some(pointer.cast_const().cast())) };
    Ok(DeviceMix {
        rate: format.nSamplesPerSec,
        channels: format.nChannels,
        channel_mask,
    })
}

/// Whether the device takes `format` in exclusive mode. An error is a refusal that is not about the format.
#[allow(unsafe_code)]
fn supported(client: &IAudioClient, format: &ExclusiveFormat) -> Result<bool, ExclusiveError> {
    let wave = format.wave();
    // SAFETY: `wave` is a complete WAVEFORMATEXTENSIBLE that outlives the call; exclusive mode returns no closest match.
    let result = unsafe {
        client.IsFormatSupported(
            AUDCLNT_SHAREMODE_EXCLUSIVE,
            std::ptr::from_ref(&wave).cast::<WAVEFORMATEX>(),
            None,
        )
    };
    match result {
        HRESULT(0) => Ok(true),
        AUDCLNT_E_UNSUPPORTED_FORMAT => Ok(false),
        other if other.is_ok() => Ok(false),
        other => Err(refusal(other)),
    }
}

struct Stream {
    client: IAudioClient,
    render_client: IAudioRenderClient,
    event: Event,
    format: ExclusiveFormat,
    frames: u32,
    latency: Duration,
}

impl Stream {
    #[allow(unsafe_code)]
    fn open(
        endpoint: Option<&str>,
        choose: impl FnOnce(DeviceMix) -> Vec<ExclusiveFormat>,
    ) -> Result<Self, ExclusiveError> {
        let (device, mut client) = activate(endpoint)?;
        let mix = mix_format(&client)?;
        let mut refused = None;
        let mut chosen = None;
        for format in choose(mix) {
            match supported(&client, &format) {
                Ok(true) => {
                    chosen = Some(format);
                    break;
                }
                Ok(false) => {}
                Err(error) => {
                    refused = Some(error);
                    if matches!(error, ExclusiveError::NotAllowed | ExclusiveError::InUse) {
                        break;
                    }
                }
            }
        }
        let format = chosen.ok_or(refused.unwrap_or(ExclusiveError::NoFormat))?;
        let wave = format.wave();
        let mut period = 0_i64;
        // SAFETY: `period` is a valid out pointer for the call.
        unsafe { client.GetDevicePeriod(Some(&mut period), None) }
            .map_err(|error| refusal(error.code()))?;
        let initialize = |client: &IAudioClient, period: i64| {
            // SAFETY: `wave` is a complete format that outlives the call; exclusive event mode takes the buffer length and
            // the period as the same value; no session GUID.
            unsafe {
                client.Initialize(
                    AUDCLNT_SHAREMODE_EXCLUSIVE,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    period,
                    period,
                    std::ptr::from_ref(&wave).cast::<WAVEFORMATEX>(),
                    None,
                )
            }
        };
        if let Err(error) = initialize(&client, period) {
            if error.code() != AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED {
                return Err(refusal(error.code()));
            }
            // The driver wants a period that is a whole number of its own blocks: ask for the size it named, on a new
            // client, as the WASAPI documentation describes.
            // SAFETY: the failed client still reports the aligned buffer size.
            let frames =
                unsafe { client.GetBufferSize() }.map_err(|error| refusal(error.code()))?;
            period = (10_000_000.0 * f64::from(frames) / f64::from(format.rate) + 0.5) as i64;
            client = activate_client(&device)?;
            initialize(&client, period).map_err(|error| refusal(error.code()))?;
        }
        let event = Event::new()?;
        // SAFETY: the event handle stays open for the life of the stream (it is dropped after the client).
        unsafe { client.SetEventHandle(event.0) }.map_err(|error| refusal(error.code()))?;
        // SAFETY: the client is initialised.
        let frames = unsafe { client.GetBufferSize() }.map_err(|error| refusal(error.code()))?;
        // SAFETY: the client is initialised for rendering.
        let render_client: IAudioRenderClient =
            unsafe { client.GetService() }.map_err(|error| refusal(error.code()))?;
        // SAFETY: the client is initialised.
        let stream_latency = unsafe { client.GetStreamLatency() }.unwrap_or(0).max(0);
        let latency = Duration::from_nanos(stream_latency as u64 * 100)
            + Duration::from_nanos(u64::from(frames) * 1_000_000_000 / u64::from(format.rate));
        Ok(Self {
            client,
            render_client,
            event,
            format,
            frames,
            latency,
        })
    }

    /// Fills the whole device buffer once. A panic in the render closure counts as a failure.
    #[allow(unsafe_code)]
    fn fill(&self, render: &mut ExclusiveRender) -> Result<(), ()> {
        // SAFETY: exclusive event mode always hands out the whole buffer; it stays valid until ReleaseBuffer.
        let data = unsafe { self.render_client.GetBuffer(self.frames) }.map_err(|_| ())?;
        if data.is_null() {
            return Err(());
        }
        let length = self.frames as usize * self.format.bytes_per_frame();
        // SAFETY: GetBuffer returned room for `frames` frames of `bytes_per_frame` bytes, owned by this thread until the
        // ReleaseBuffer below, and nothing else aliases it.
        let bytes = unsafe { std::slice::from_raw_parts_mut(data, length) };
        let rendered = catch_unwind(AssertUnwindSafe(|| render(bytes, self.latency))).is_ok();
        if !rendered {
            bytes.fill(0);
        }
        // SAFETY: releases exactly the frames taken above.
        unsafe { self.render_client.ReleaseBuffer(self.frames, 0) }.map_err(|_| ())?;
        if rendered { Ok(()) } else { Err(()) }
    }

    #[allow(unsafe_code)]
    fn start(&self) -> Result<(), ()> {
        // SAFETY: the client is initialised and its buffer is filled.
        unsafe { self.client.Start() }.map_err(|_| ())
    }

    #[allow(unsafe_code)]
    fn run(self, mut render: ExclusiveRender, stop: &AtomicBool, failed: &AtomicBool) {
        let mut task = 0;
        // SAFETY: a constant task name and a valid out pointer. Failure only means normal priority.
        let priority = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) }.ok();
        let mut missed = 0;
        while !stop.load(Ordering::Acquire) {
            // SAFETY: the event is open for the life of `self`.
            let woke = unsafe { WaitForSingleObject(self.event.0, BEAT_WAIT_MS) };
            if stop.load(Ordering::Acquire) {
                break;
            }
            if woke == WAIT_OBJECT_0 {
                missed = 0;
                if self.fill(&mut render).is_err() {
                    failed.store(true, Ordering::Release);
                    break;
                }
            } else {
                missed += 1;
                if missed >= MISSED_BEATS {
                    failed.store(true, Ordering::Release);
                    break;
                }
            }
        }
        // SAFETY: the client was started above; stopping a stopped or invalidated stream only returns an error.
        let _ = unsafe { self.client.Stop() };
        if let Some(handle) = priority {
            // SAFETY: the handle came from AvSetMmThreadCharacteristicsW on this thread.
            let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_24_bit_format_in_a_32_bit_container_is_described_as_windows_expects() {
        let format = ExclusiveFormat {
            rate: 96_000,
            channels: 2,
            channel_mask: 0x3,
            container_bits: 32,
            valid_bits: 24,
            float: false,
        };
        assert_eq!(format.bytes_per_frame(), 8);
        let wave = format.wave();
        let header = wave.Format;
        assert_eq!({ header.wFormatTag }, 0xFFFE);
        assert_eq!({ header.nBlockAlign }, 8);
        assert_eq!({ header.nAvgBytesPerSec }, 768_000);
        assert_eq!({ header.wBitsPerSample }, 32);
        assert_eq!({ header.cbSize }, 22);
        let samples = wave.Samples;
        #[allow(unsafe_code)]
        // SAFETY: the union was written through wValidBitsPerSample, and every member is a u16.
        let valid = unsafe { samples.wValidBitsPerSample };
        assert_eq!(valid, 24);
        assert_eq!({ wave.SubFormat }, KSDATAFORMAT_SUBTYPE_PCM);
        let float = ExclusiveFormat {
            container_bits: 32,
            valid_bits: 32,
            float: true,
            ..format
        };
        assert_eq!({ float.wave().SubFormat }, KSDATAFORMAT_SUBTYPE_IEEE_FLOAT);
    }

    #[test]
    fn an_open_that_answers_after_the_timeout_is_told_to_start_nothing() {
        // In time: the answer is taken.
        let (reply, waiter) = handoff::<u32>();
        assert!(reply.deliver(1));
        assert_eq!(waiter.wait(Duration::from_millis(10)), Some(1));

        // Too late: the caller gives up first, so the thread learns it and its answer is refused.
        let (reply, waiter) = handoff::<u32>();
        let late = thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            (reply.abandoned(), reply.deliver(2))
        });
        assert_eq!(waiter.wait(Duration::from_millis(20)), None);
        assert_eq!(
            late.join().unwrap(),
            (true, false),
            "a late open neither keeps nor starts the device"
        );

        // Answers racing the timeout: whichever side takes the lock first decides, and both agree.
        for _ in 0..200 {
            let (reply, waiter) = handoff::<u32>();
            let racer = thread::spawn(move || reply.deliver(3));
            let taken = waiter.wait(Duration::from_micros(1));
            let delivered = racer.join().unwrap();
            assert_eq!(
                taken.is_some(),
                delivered,
                "the caller has the stream exactly when the thread starts it"
            );
        }
    }

    #[test]
    fn a_start_that_fails_is_a_refusal_the_caller_can_fall_back_from() {
        let format = ExclusiveFormat {
            rate: 44_100,
            channels: 2,
            channel_mask: 0x3,
            container_bits: 16,
            valid_bits: 16,
            float: false,
        };

        // Initialize worked but Start did not: the caller gets an error, never a stream that does not play.
        let (reply, waiter) = handoff();
        assert!(!start_and_hand_over(&reply, format, || Err(())));
        assert_eq!(
            waiter.wait(Duration::from_millis(10)),
            Some(Err(ExclusiveError::Failed))
        );

        // Start worked: the caller has the stream.
        let (reply, waiter) = handoff();
        assert!(start_and_hand_over(&reply, format, || Ok(())));
        assert_eq!(waiter.wait(Duration::from_millis(10)), Some(Ok(format)));

        // The caller gave up: the device is not started at all.
        let (reply, waiter) = handoff();
        assert_eq!(waiter.wait(Duration::from_micros(1)), None);
        let mut ran = false;
        assert!(!start_and_hand_over(&reply, format, || {
            ran = true;
            Ok(())
        }));
        assert!(!ran, "an abandoned open never starts the device");

        // Starts racing the timeout: the caller has a stream exactly when one was started.
        for _ in 0..200 {
            let (reply, waiter) = handoff();
            let racer = thread::spawn(move || start_and_hand_over(&reply, format, || Ok(())));
            let taken = waiter.wait(Duration::from_micros(1));
            let started = racer.join().unwrap();
            assert_eq!(taken.is_some(), started);
        }
    }

    #[test]
    fn refusals_name_the_reason_windows_gives() {
        assert_eq!(refusal(AUDCLNT_E_DEVICE_IN_USE), ExclusiveError::InUse);
        assert_eq!(
            refusal(AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED),
            ExclusiveError::NotAllowed
        );
        assert_eq!(
            refusal(AUDCLNT_E_UNSUPPORTED_FORMAT),
            ExclusiveError::NoFormat
        );
        assert_eq!(
            refusal(AUDCLNT_E_DEVICE_INVALIDATED),
            ExclusiveError::DeviceMissing
        );
        assert_eq!(
            refusal(HRESULT(0x8000_4005_u32 as i32)),
            ExclusiveError::Failed
        );
        assert_eq!(default_mask(2), 0x3);
        assert_eq!(default_mask(6), 0x3F);
    }

    /// Asks the default output device which exclusive formats it takes, without opening a stream, so nothing is taken
    /// from other apps. Run by hand on a PC with a sound device: `cargo test -p banana-win32 -- --ignored probe`.
    #[test]
    #[ignore = "needs a real audio device"]
    #[allow(clippy::print_stderr)]
    fn probe_lists_what_the_default_device_takes_without_opening_it() {
        let (mix, checked) = probe_exclusive(None, |mix| {
            [44_100, 48_000, 88_200, 96_000, 176_400, 192_000]
                .into_iter()
                .flat_map(|rate| {
                    [
                        (16, 16, false),
                        (24, 24, false),
                        (32, 24, false),
                        (32, 32, false),
                        (32, 32, true),
                    ]
                    .into_iter()
                    .map(move |(container_bits, valid_bits, float)| ExclusiveFormat {
                        rate,
                        channels: mix.channels,
                        channel_mask: mix.channel_mask,
                        container_bits,
                        valid_bits,
                        float,
                    })
                })
                .collect()
        })
        .expect("the default device answers");
        assert!(mix.rate >= 8_000 && mix.channels >= 1);
        let taken: Vec<_> = checked
            .iter()
            .filter(|(_, ok)| *ok)
            .map(|(format, _)| {
                (
                    format.rate,
                    format.container_bits,
                    format.valid_bits,
                    format.float,
                )
            })
            .collect();
        // Shown with --nocapture: the formats this device takes in exclusive mode.
        eprintln!("mix {mix:?}; exclusive formats taken: {taken:?}");
    }
}
