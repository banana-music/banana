//! NDJSON framing for the helper's stdout, plus the host-side event rate limiter.
//!
//! The helper is untrusted input. A line is never allowed to grow past [`crate::protocol::MAX_EVENT_BYTES`]: an oversized line is
//! discarded up to its newline and reported once as [`Frame::Overflow`], so the reader never holds more than the cap in memory.

use crate::protocol::MAX_EVENT_BYTES;
use std::io::{self, BufRead};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
pub enum Frame {
    /// One non-blank line, without its terminator.
    Line(String),
    /// A line longer than the cap. Its bytes were dropped.
    Overflow,
    /// A line that is not valid UTF-8.
    Invalid,
    /// End of stream. A final line without a newline is dropped.
    Eof,
}

/// Reads lines from any buffered reader. Blank lines (the helper prints one at startup) are skipped.
#[derive(Debug)]
pub struct LineReader<R: BufRead> {
    inner: R,
    buf: Vec<u8>,
    cap: usize,
    discarding: bool,
}

impl<R: BufRead> LineReader<R> {
    pub fn new(inner: R) -> Self {
        Self::with_cap(inner, MAX_EVENT_BYTES)
    }

    pub fn with_cap(inner: R, cap: usize) -> Self {
        Self {
            inner,
            buf: Vec::new(),
            cap,
            discarding: false,
        }
    }

    pub fn next_frame(&mut self) -> io::Result<Frame> {
        loop {
            let available = match self.inner.fill_buf() {
                Ok(a) => a,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if available.is_empty() {
                return Ok(Frame::Eof);
            }
            let newline = available.iter().position(|&b| b == b'\n');
            let take = newline.map_or(available.len(), |p| p);
            let consume = newline.map_or(available.len(), |p| p + 1);
            if !self.discarding {
                if self.buf.len() + take > self.cap {
                    // The overflow is reported once the line ends, so a never-ending line costs no memory and one report.
                    self.buf = Vec::new();
                    self.discarding = true;
                } else {
                    self.buf.extend_from_slice(&available[..take]);
                }
            }
            self.inner.consume(consume);
            if newline.is_none() {
                continue;
            }
            if self.discarding {
                self.discarding = false;
                return Ok(Frame::Overflow);
            }
            let mut line = std::mem::take(&mut self.buf);
            while line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            return Ok(match String::from_utf8(line) {
                Ok(s) => Frame::Line(s),
                Err(_) => Frame::Invalid,
            });
        }
    }
}

/// Token bucket on a caller-supplied clock (time since the helper started), so tests need no sleeping.
#[derive(Clone, Debug)]
pub struct RateLimiter {
    burst: f64,
    per_second: f64,
    tokens: f64,
    last: Duration,
}

impl RateLimiter {
    pub fn new(burst: u32, per_second: u32) -> Self {
        Self {
            burst: f64::from(burst),
            per_second: f64::from(per_second),
            tokens: f64::from(burst),
            last: Duration::ZERO,
        }
    }

    /// Takes one token if there is one.
    pub fn allow(&mut self, now: Duration) -> bool {
        let elapsed = now.saturating_sub(self.last).as_secs_f64();
        self.last = self.last.max(now);
        self.tokens = (self.tokens + elapsed * self.per_second).min(self.burst);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor};

    fn reader(bytes: &[u8], cap: usize) -> LineReader<BufReader<Cursor<Vec<u8>>>> {
        // A tiny buffer forces lines to arrive in several pieces.
        LineReader::with_cap(
            BufReader::with_capacity(7, Cursor::new(bytes.to_vec())),
            cap,
        )
    }

    fn all(r: &mut LineReader<impl BufRead>) -> Vec<Frame> {
        let mut out = Vec::new();
        loop {
            let f = r.next_frame().expect("read");
            let done = f == Frame::Eof;
            out.push(f);
            if done {
                return out;
            }
        }
    }

    #[test]
    fn skips_blank_startup_line_and_crlf() {
        let frames = all(&mut reader(b"\n\r\n  \n{\"a\":1}\r\n{\"b\":2}\n", 100));
        assert_eq!(
            frames,
            vec![
                Frame::Line("{\"a\":1}".into()),
                Frame::Line("{\"b\":2}".into()),
                Frame::Eof
            ]
        );
    }

    #[test]
    fn oversize_line_is_dropped_whole_and_reading_continues() {
        let mut data = vec![b'x'; 5000];
        data.push(b'\n');
        data.extend_from_slice(b"ok\n");
        let frames = all(&mut reader(&data, 100));
        assert_eq!(
            frames,
            vec![Frame::Overflow, Frame::Line("ok".into()), Frame::Eof]
        );
    }

    #[test]
    fn line_exactly_at_the_cap_is_accepted() {
        let mut data = vec![b'y'; 100];
        data.push(b'\n');
        let frames = all(&mut reader(&data, 100));
        assert_eq!(frames, vec![Frame::Line("y".repeat(100)), Frame::Eof]);
    }

    #[test]
    fn invalid_utf8_is_reported_not_panicked() {
        let frames = all(&mut reader(&[0xff, 0xfe, b'\n', b'a', b'\n'], 100));
        assert_eq!(
            frames,
            vec![Frame::Invalid, Frame::Line("a".into()), Frame::Eof]
        );
    }

    #[test]
    fn unterminated_final_line_is_dropped() {
        let frames = all(&mut reader(b"a\nb", 100));
        assert_eq!(frames, vec![Frame::Line("a".into()), Frame::Eof]);
    }

    #[test]
    fn memory_stays_bounded_while_discarding() {
        let mut data = vec![b'z'; 2_000_000];
        data.push(b'\n');
        let mut r = reader(&data, 1000);
        assert_eq!(r.next_frame().expect("read"), Frame::Overflow);
        assert!(r.buf.capacity() < 1000);
    }

    #[test]
    fn limiter_allows_burst_then_refills() {
        let mut l = RateLimiter::new(3, 2);
        let t0 = Duration::ZERO;
        assert!(l.allow(t0) && l.allow(t0) && l.allow(t0));
        assert!(!l.allow(t0));
        assert!(!l.allow(Duration::from_millis(400)));
        assert!(l.allow(Duration::from_millis(600)));
        assert!(!l.allow(Duration::from_millis(600)));
        // time never runs backwards
        assert!(!l.allow(Duration::from_millis(100)));
    }
}
