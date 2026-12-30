use std::collections::VecDeque;
use std::fs::{File, Metadata};
use std::io::ErrorKind;
use std::path::Path;

use banana_core::cloud::only_in_cloud;
use banana_core::player::UnavailableReason::{
    self, DecodeFailed, FileMissing, OnlyInCloud, UnsupportedFormat,
};
use banana_core::sound::ResamplerQuality;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, FixedAsync, Indexing, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};
use symphonia::core::codecs::audio::AudioDecoder;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::common::Limit;
use symphonia::core::errors::{Error, SeekErrorKind};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::well_known::FORMAT_ID_OGG;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Time, TimeBase, Timestamp};

use crate::loudness::Tags;
use crate::opus;
use crate::output::Format;

const CHUNK: usize = 512;
/// A tag value larger than this is skipped. Loudness values are a few dozen bytes.
const MAX_TAG_BYTES: usize = 8 * 1024;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_PACKET_FRAMES: usize = 65_536;
const MAX_PACKET_BYTES: usize = 8 * 1024 * 1024;
const MAX_CHANNELS: usize = 32;
/// How many seconds of damaged audio in a row play as silence before the song fails. A lost 64 KiB block of a 128 kbps file
/// is 4 seconds.
const MAX_DAMAGE_SECS: f64 = 5.0;

pub(crate) struct Decoder {
    tags: Tags,
    rate: Option<u32>,
    reader: Box<dyn FormatReader>,
    codec: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    /// Set for an Opus song, which says itself where its sound begins and how loud it is.
    opus: Option<opus::Song>,
    /// Samples before this are decoded but not heard.
    seek_target: Option<Timestamp>,
    samples: Vec<f32>,
    input: VecDeque<f32>,
    first_packet: Option<(u32, usize, Timestamp)>,
    resample: Option<Conversion>,
    /// How carefully a rate conversion is done. Read when the conversion is built, at the first packet after an open or a seek.
    resampler: ResamplerQuality,
    source_rate: Option<u32>,
    /// The bits per sample the file declares: lossless files do, compressed ones have none.
    bits: Option<u16>,
    source_channels: Option<usize>,
    /// The rate and channel count of the last packet that decoded, which a damaged packet's silence takes over.
    shape: Option<(u32, usize)>,
    /// The seconds of damaged packets since the last good one.
    damage: f64,
    eof: bool,
}

impl Decoder {
    pub(crate) fn open(path: &Path) -> Result<Self, UnavailableReason> {
        let metadata = path.symlink_metadata().map_err(open_reason)?;
        if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
            return Err(UnsupportedFormat);
        }
        // Reading it would hold the player up until macOS has downloaded the whole song.
        if in_cloud(path, &metadata) {
            return Err(OnlyInCloud);
        }
        let file = File::open(path).map_err(open_reason)?;
        if file.metadata().map_err(open_reason)?.len() > MAX_FILE_BYTES {
            return Err(UnsupportedFormat);
        }
        // Tags are read for their loudness values only. Pictures are never kept.
        let metadata_options = MetadataOptions::default()
            .limit_tag_bytes(Limit::Maximum(MAX_TAG_BYTES))
            .limit_visual_bytes(Limit::Maximum(0));
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut reader = symphonia::default::get_probe()
            .probe(&Hint::new(), stream, Default::default(), metadata_options)
            .map_err(|_| UnsupportedFormat)?;
        let mut tags = Tags::default();
        {
            let mut log = reader.metadata();
            loop {
                if let Some(revision) = log.current() {
                    tags.merge(Tags::read(revision));
                }
                if log.pop().is_none() {
                    break;
                }
            }
        }
        // A seek in the Ogg reader never ends once it meets a packet of another stream.
        if reader.format_info().format == FORMAT_ID_OGG && reader.tracks().len() != 1 {
            return Err(UnsupportedFormat);
        }
        let track = reader
            .default_track(TrackType::Audio)
            .ok_or(UnsupportedFormat)?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio())
            .ok_or(UnsupportedFormat)?;
        let codecs = opus::codecs();
        if codecs.get_audio_decoder(params.codec).is_none() {
            return Err(UnsupportedFormat);
        }
        let opus = if params.codec == CODEC_ID_OPUS {
            let header = params.extra_data.as_deref().unwrap_or_default();
            tags = tags.for_opus();
            Some(opus::Song::read(header, track.start_ts)?)
        } else {
            None
        };
        if params
            .max_frames_per_packet
            .is_some_and(|frames| frames > MAX_PACKET_FRAMES as u64)
            || params
                .channels
                .as_ref()
                .is_some_and(|channels| channels.count() > MAX_CHANNELS)
        {
            return Err(DecodeFailed);
        }
        let codec = match opus {
            Some(_) => opus::decoder(params),
            None => codecs.make_audio_decoder(params, &Default::default()),
        }
        .map_err(|_| DecodeFailed)?;
        let bits = params
            .bits_per_sample
            .filter(|bits| (8..=32).contains(bits))
            .and_then(|bits| u16::try_from(bits).ok());

        Ok(Self {
            tags,
            rate: params.sample_rate,
            track_id: track.id,
            time_base: track.time_base,
            reader,
            codec,
            seek_target: opus.map(|song| song.start()),
            opus,
            samples: Vec::new(),
            input: VecDeque::new(),
            first_packet: None,
            resample: None,
            resampler: ResamplerQuality::default(),
            source_rate: None,
            bits,
            source_channels: None,
            shape: None,
            damage: 0.0,
            eof: false,
        })
    }

    /// The file's bit depth, when it declares one.
    pub(crate) fn bits(&self) -> Option<u16> {
        self.bits
    }

    /// The decoded channel count, once a packet was decoded.
    pub(crate) fn channels(&self) -> Option<usize> {
        self.source_channels
            .or(self.first_packet.map(|(_, channels, _)| channels))
    }

    /// Whether the samples this decoder hands over for `output` are the file's own 16-bit (or narrower) values: no rate
    /// conversion and no mix of several channels into one.
    pub(crate) fn exact_16_bit(&self, output: Format) -> bool {
        let rate = self
            .source_rate
            .or(self.first_packet.map(|(rate, _, _)| rate));
        self.bits.is_some_and(|bits| bits <= 16)
            && rate == Some(output.rate)
            && !(output.channels == 1 && self.channels().is_some_and(|channels| channels > 1))
    }

    /// Sets the quality of a rate conversion that has not started yet. One already running keeps its own until the
    /// next seek.
    pub(crate) fn set_resampler(&mut self, quality: ResamplerQuality) {
        self.resampler = quality;
    }

    /// The loudness tags the file carries.
    pub(crate) fn tags(&self) -> Tags {
        self.tags
    }

    /// The sample rate the file declares, if it does.
    pub(crate) fn rate(&self) -> Option<u32> {
        self.rate
    }

    pub(crate) fn seek(&mut self, position_ms: u32) -> Result<(), UnavailableReason> {
        let (to, heard) = match self.opus {
            Some(song) => {
                let (to, heard) = song.seek(position_ms, self.track_id);
                (to, Some(heard))
            }
            None => {
                let time = Time::from_millis_u64(u64::from(position_ms));
                let track_id = Some(self.track_id);
                (SeekTo::Time { time, track_id }, None)
            }
        };
        let target = match self.reader.seek(SeekMode::Accurate, to) {
            Ok(result) => Some(result.required_ts),
            // The last moment of the song or after it: nothing is left to play. The file itself is fine.
            Err(Error::SeekError(SeekErrorKind::OutOfRange)) => None,
            Err(Error::IoError(err)) if err.kind() == ErrorKind::UnexpectedEof => None,
            Err(_) => return Err(DecodeFailed),
        };
        self.codec.reset();
        self.seek_target = target.map(|required| heard.unwrap_or(required));
        self.input.clear();
        self.resample = None;
        self.source_rate = None;
        self.first_packet = None;
        self.damage = 0.0;
        self.eof = target.is_none();
        Ok(())
    }

    pub(crate) fn read(
        &mut self,
        output: Format,
        samples: &mut Vec<f32>,
    ) -> Result<bool, UnavailableReason> {
        let channels = output.channels;
        let block = CHUNK * channels;
        for _ in 0..32 {
            if self.input.len() >= block || self.eof {
                break;
            }
            self.read_packet(output)?;
        }

        samples.clear();
        if self.input.len() < block && !self.eof {
            return Ok(false);
        }
        if let Some(conversion) = &mut self.resample {
            conversion.read(&mut self.input, channels, output.rate, self.eof, samples)?;
        } else {
            let available = self.input.len().min(block);
            samples.extend(self.input.drain(..available));
        }
        Ok(
            self.eof
                && self.input.is_empty()
                && self.resample.as_ref().is_none_or(Conversion::done),
        )
    }

    // Probe the decoded rate, preserving the first packet for normal playback.
    pub(crate) fn probe_rate(&mut self) -> Result<Option<u32>, UnavailableReason> {
        if self.source_rate.is_some() {
            return Ok(self.source_rate);
        }
        if self.first_packet.is_none() && !self.eof {
            self.first_packet = self.decode_packet()?;
        }
        // At the end no packet is left to ask, and the output can stay as the file says.
        Ok(match self.first_packet {
            Some((rate, _, _)) => Some(rate),
            None => self.rate.filter(|_| self.eof),
        })
    }

    pub(crate) fn at_eof(&self) -> bool {
        self.eof
    }

    fn decode_packet(&mut self) -> Result<Option<(u32, usize, Timestamp)>, UnavailableReason> {
        let packet = match self.reader.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => return self.end(),
            Err(Error::IoError(err)) if err.kind() == ErrorKind::UnexpectedEof => {
                return self.end();
            }
            Err(_) => return Err(DecodeFailed),
        };
        if packet.track_id != self.track_id {
            return Ok(None);
        }
        if packet.data.len() > MAX_PACKET_BYTES {
            return Err(DecodeFailed);
        }
        // libopus makes up 120 ms of sound for a packet with nothing in it.
        if self.opus.is_some() && packet.data.is_empty() {
            return self.damaged(&packet);
        }
        let audio = match self.codec.decode(&packet) {
            Ok(audio) => audio,
            // Before anything decoded, a feature the codec lacks is the file's own. Later it is a damaged packet read as one.
            Err(Error::Unsupported(_)) if self.shape.is_none() => return Err(DecodeFailed),
            // The packet is in memory by now, so an I/O error only means that its data ended too soon.
            Err(Error::DecodeError(_) | Error::IoError(_) | Error::Unsupported(_)) => {
                return self.damaged(&packet);
            }
            Err(_) => return Err(DecodeFailed),
        };
        let rate = audio.spec().rate();
        let source_channels = audio.spec().channels().count();
        if !(8_000..=384_000).contains(&rate)
            || !(1..=MAX_CHANNELS).contains(&source_channels)
            || audio.samples_interleaved() / source_channels > MAX_PACKET_FRAMES
        {
            return Err(DecodeFailed);
        }
        self.samples.resize(audio.samples_interleaved(), 0.0);
        audio.copy_to_slice_interleaved(&mut self.samples);
        if let Some(song) = self.opus
            && song.gain != 1.0
        {
            for sample in &mut self.samples {
                *sample *= song.gain;
            }
        }
        self.shape = Some((rate, source_channels));
        self.damage = 0.0;
        Ok(Some((rate, source_channels, packet.pts)))
    }

    /// The end of the file. One in which nothing decoded is broken, not an empty song.
    fn end(&mut self) -> Result<Option<(u32, usize, Timestamp)>, UnavailableReason> {
        if self.shape.is_none() && self.damage > 0.0 {
            return Err(DecodeFailed);
        }
        self.eof = true;
        Ok(None)
    }

    /// Stands in for a packet that does not decode: silence of the same length, so one damaged spot does not end the song
    /// and the time shown stays right. Nothing before the first good packet. Fails once too much in a row is damaged.
    fn damaged(
        &mut self,
        packet: &Packet,
    ) -> Result<Option<(u32, usize, Timestamp)>, UnavailableReason> {
        let seconds = i64::try_from(packet.dur.get())
            .ok()
            .zip(self.time_base)
            .and_then(|(dur, base)| base.calc_time(Timestamp::from(dur)))
            .map_or(0.0, |time| time.as_secs_f64());
        // A packet that names no length still counts for something.
        self.damage += seconds.max(0.001);
        if self.damage > MAX_DAMAGE_SECS {
            return Err(DecodeFailed);
        }
        let Some((rate, channels)) = self.shape else {
            return Ok(None);
        };
        let frames = ((seconds * f64::from(rate)).round() as usize).min(MAX_PACKET_FRAMES);
        self.samples.clear();
        self.samples.resize(frames * channels, 0.0);
        Ok(Some((rate, channels, packet.pts)))
    }

    fn read_packet(&mut self, output: Format) -> Result<(), UnavailableReason> {
        let packet = match self.first_packet.take() {
            Some(packet) => Some(packet),
            None => self.decode_packet()?,
        };
        let Some((rate, source_channels, pts)) = packet else {
            return Ok(());
        };
        self.source_channels = Some(source_channels);
        match self.source_rate {
            Some(old) if old != rate => return Err(DecodeFailed),
            None => {
                self.source_rate = Some(rate);
                if rate != output.rate {
                    self.resample = Some(Conversion::new(rate, output, self.resampler)?);
                }
            }
            Some(_) => {}
        }
        let frames = self.samples.len() / source_channels;
        let skip = self.seek_target.map_or(0, |target| {
            let delta = target.get().saturating_sub(pts.get()).max(0);
            self.time_base
                .and_then(|base| base.calc_time(Timestamp::from(delta)))
                .map_or(0, |time| {
                    (time.as_secs_f64() * f64::from(rate)).round() as usize
                })
        });
        if skip >= frames {
            return Ok(());
        }
        self.seek_target = None;
        for frame in self.samples.chunks_exact(source_channels).skip(skip) {
            if output.channels == 1 && source_channels > 1 {
                self.input
                    .push_back(frame.iter().sum::<f32>() / source_channels as f32);
            } else if source_channels == 1 {
                self.input
                    .extend(std::iter::repeat_n(frame[0], output.channels.min(2)));
                self.input
                    .extend(std::iter::repeat_n(0.0, output.channels.saturating_sub(2)));
            } else {
                self.input
                    .extend((0..output.channels).map(|i| frame.get(i).copied().unwrap_or(0.0)));
            }
        }
        Ok(())
    }
}

/// The system does not let a program set the mark of a file in the cloud, so tests name the files that have it.
fn in_cloud(path: &Path, metadata: &Metadata) -> bool {
    #[cfg(test)]
    if crate::tests::IN_CLOUD.lock().unwrap().contains(path) {
        return true;
    }
    let _ = path;
    only_in_cloud(metadata)
}

fn open_reason(err: std::io::Error) -> UnavailableReason {
    if err.kind() == ErrorKind::NotFound {
        FileMissing
    } else {
        DecodeFailed
    }
}

struct Conversion {
    resampler: Async<f32>,
    source_rate: u32,
    fed: u64,
    sent: u64,
    target: Option<u64>,
    discard: usize,
    input: Vec<f32>,
    output: Vec<f32>,
}

/// The sinc filter for each quality. Balanced is what Banana used before the choice existed. Best uses a filter twice as
/// long with a finer, cubic-interpolated table, for a steeper cut and less aliasing; Fast a short one.
pub(crate) fn sinc_parameters(quality: ResamplerQuality) -> SincInterpolationParameters {
    let (sinc_len, oversampling_factor, interpolation, window) = match quality {
        ResamplerQuality::Fast => (64, 32, SincInterpolationType::Linear, WindowFunction::Hann2),
        ResamplerQuality::Balanced => (
            128,
            64,
            SincInterpolationType::Linear,
            WindowFunction::BlackmanHarris2,
        ),
        ResamplerQuality::Best => (
            256,
            256,
            SincInterpolationType::Cubic,
            WindowFunction::BlackmanHarris2,
        ),
    };
    SincInterpolationParameters {
        sinc_len,
        f_cutoff: None,
        interpolation,
        oversampling_factor,
        window,
    }
}

impl Conversion {
    fn new(
        source_rate: u32,
        format: Format,
        quality: ResamplerQuality,
    ) -> Result<Self, UnavailableReason> {
        let resampler = Async::new_sinc(
            f64::from(format.rate) / f64::from(source_rate),
            1.0,
            &sinc_parameters(quality),
            CHUNK,
            format.channels,
            FixedAsync::Input,
        )
        .map_err(|_| DecodeFailed)?;
        Ok(Self {
            input: Vec::with_capacity(CHUNK * format.channels),
            output: vec![0.0; resampler.output_frames_max() * format.channels],
            discard: resampler.output_delay(),
            resampler,
            source_rate,
            fed: 0,
            sent: 0,
            target: None,
        })
    }

    fn done(&self) -> bool {
        self.target == Some(self.sent)
    }

    fn read(
        &mut self,
        queue: &mut VecDeque<f32>,
        channels: usize,
        rate: u32,
        eof: bool,
        samples: &mut Vec<f32>,
    ) -> Result<(), UnavailableReason> {
        if eof && self.target.is_none() {
            let total = self.fed + (queue.len() / channels) as u64;
            self.target = Some(
                (total * u64::from(rate) + u64::from(self.source_rate / 2))
                    / u64::from(self.source_rate),
            );
        }
        if self.done() {
            queue.clear();
            return Ok(());
        }
        let available = self
            .resampler
            .input_frames_next()
            .min(queue.len() / channels);
        self.input.clear();
        self.input.extend(queue.drain(..available * channels));
        self.fed += available as u64;
        let input =
            InterleavedSlice::new(&self.input, channels, available).map_err(|_| DecodeFailed)?;
        let capacity = self.output.len() / channels;
        let mut output = InterleavedSlice::new_mut(&mut self.output, channels, capacity)
            .map_err(|_| DecodeFailed)?;
        let (_, written) = self
            .resampler
            .process_into_buffer(
                &input,
                &mut output,
                Some(&Indexing::new().partial_len(available)),
            )
            .map_err(|_| DecodeFailed)?;
        let discard = written.min(self.discard);
        self.discard -= discard;
        let frames = (written - discard) as u64;
        let keep = self.target.map_or(frames, |target| {
            frames.min(target.saturating_sub(self.sent))
        });
        samples.extend_from_slice(
            &self.output[discard * channels..(discard + keep as usize) * channels],
        );
        self.sent += keep;
        Ok(())
    }
}
