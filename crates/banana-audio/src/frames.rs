//! The decoded frames on their way from the worker to the output: at most a quarter of a second of sound.
//!
//! What a frame is and its samples travel in two lock-free rings, so the samples take only the room of the channels the
//! device has. One ring of whole frames kept room for [`MAX_CHANNELS`] in each: 1.8 MB for stereo at 48 kHz and four times
//! that at 192 kHz, all of it touched while a song plays.

use rtrb::{Consumer, Producer, RingBuffer};

use crate::loudness::Norm;
use crate::output::{Frame, MAX_CHANNELS};

struct About {
    generation: u64,
    index: u64,
    norm: Norm,
    exact16: bool,
}

pub(crate) struct FrameWriter {
    about: Producer<About>,
    samples: Producer<f32>,
    channels: usize,
}

pub(crate) struct FrameReader {
    about: Consumer<About>,
    samples: Consumer<f32>,
    channels: usize,
}

/// Room for `frames` frames of `channels` samples each.
pub(crate) fn queue(frames: usize, channels: usize) -> (FrameWriter, FrameReader) {
    debug_assert!((1..=MAX_CHANNELS).contains(&channels));
    let (about, next_about) = RingBuffer::new(frames);
    let (samples, next_samples) = RingBuffer::new(frames * channels);
    (
        FrameWriter {
            about,
            samples,
            channels,
        },
        FrameReader {
            about: next_about,
            samples: next_samples,
            channels,
        },
    )
}

impl FrameWriter {
    /// How many frames fit now.
    pub(crate) fn slots(&self) -> usize {
        self.about.slots().min(self.samples.slots() / self.channels)
    }

    pub(crate) fn capacity(&self) -> usize {
        self.about.buffer().capacity()
    }

    /// Adds one frame, or gives it back when there is no room.
    pub(crate) fn push(&mut self, frame: Frame) -> Result<(), Frame> {
        if self.about.is_full() {
            return Err(frame);
        }
        // The samples go first: once the output sees the frame, they are there.
        let Ok(mut room) = self.samples.write_chunk(self.channels) else {
            return Err(frame);
        };
        // The ring's length is a multiple of the channels, so a frame never lies around its end.
        room.as_mut_slices()
            .0
            .copy_from_slice(&frame.samples[..self.channels]);
        room.commit_all();
        let about = About {
            generation: frame.generation,
            index: frame.index,
            norm: frame.norm,
            exact16: frame.exact16,
        };
        // Only this side fills the ring, so the room seen above is still there.
        let _ = self.about.push(about);
        Ok(())
    }
}

impl FrameReader {
    /// The generation of the next frame.
    pub(crate) fn next_generation(&self) -> Option<u64> {
        self.about.peek().ok().map(|about| about.generation)
    }

    pub(crate) fn pop(&mut self) -> Option<Frame> {
        let about = self.about.pop().ok()?;
        let mut frame = Frame {
            generation: about.generation,
            index: about.index,
            norm: about.norm,
            exact16: about.exact16,
            samples: [0.0; MAX_CHANNELS],
        };
        let samples = self.samples.read_chunk(self.channels).ok()?;
        frame.samples[..self.channels].copy_from_slice(samples.as_slices().0);
        samples.commit_all();
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(index: u64, samples: &[f32]) -> Frame {
        Frame::new(index / 10, index, samples, Norm::UNITY).exact16(index % 2 == 0)
    }

    #[test]
    fn frames_come_out_as_they_went_in_and_a_full_queue_gives_the_frame_back() {
        for channels in [1, 2, 6, MAX_CHANNELS] {
            let samples = |index: u64| -> Vec<f32> {
                (0..channels)
                    .map(|channel| index as f32 + channel as f32 / 100.0)
                    .collect()
            };
            let (mut writer, mut reader) = queue(5, channels);
            assert_eq!((writer.slots(), writer.capacity()), (5, 5));
            assert!(reader.next_generation().is_none() && reader.pop().is_none());
            let (mut put, mut got) = (0, 0);
            // Many times round both rings, always filled to the brim.
            for take in [5, 1, 3, 2, 4, 5, 1, 1, 5] {
                while writer.push(frame(put, &samples(put))).is_ok() {
                    put += 1;
                }
                assert_eq!((writer.slots(), put - got), (0, 5));
                let back = writer.push(frame(99, &samples(99))).err();
                assert_eq!(back.map(|frame| frame.index), Some(99));
                for _ in 0..take {
                    assert_eq!(reader.next_generation(), Some(got / 10));
                    let out = reader.pop().expect("a frame waits");
                    assert_eq!((out.index, out.exact16), (got, got % 2 == 0));
                    assert_eq!(out.samples[..channels], samples(got));
                    assert!(out.samples[channels..].iter().all(|sample| *sample == 0.0));
                    got += 1;
                }
                assert_eq!(writer.slots(), take as usize);
            }
        }
    }

    #[test]
    fn two_threads_lose_and_mix_nothing() {
        const FRAMES: u64 = 200_000;
        let (mut writer, mut reader) = queue(64, 2);
        let feeding = std::thread::spawn(move || {
            for index in 0..FRAMES {
                let mut next = frame(index, &[index as f32, -(index as f32)]);
                while let Err(back) = writer.push(next) {
                    next = back;
                    std::thread::yield_now();
                }
            }
        });
        for index in 0..FRAMES {
            let out = loop {
                match reader.pop() {
                    Some(frame) => break frame,
                    None => std::thread::yield_now(),
                }
            };
            assert_eq!(out.index, index);
            assert_eq!(out.samples[..2], [index as f32, -(index as f32)]);
        }
        feeding.join().unwrap();
    }
}
