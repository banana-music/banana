//! A small WebSocket client (RFC 6455) for Banana's introducer: text messages only, each at most [`MAX_MESSAGE`] bytes,
//! no extensions and no fragments. What the server sends is checked as strictly as the server checks Banana: a server
//! frame that is masked, fragmented, too long or has reserved bits ends the connection.

use std::io::{self, ErrorKind, Read, Write};
use std::time::{Duration, Instant};

use aws_lc_rs::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

/// Largest message either way, as the introducer allows.
pub const MAX_MESSAGE: usize = 6 * 1024;
/// The server's whole answer to the upgrade must fit in this.
const MAX_ANSWER: usize = 8 * 1024;
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// The connection under the WebSocket: a TCP stream, or TLS over one.
pub trait Duplex: Read + Write + Send {
    /// How long one read may wait. The session reads with a short wait, so it can send between reads.
    fn set_read_timeout(&self, wait: Option<Duration>) -> io::Result<()>;
}

impl Duplex for std::net::TcpStream {
    fn set_read_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        std::net::TcpStream::set_read_timeout(self, wait)
    }
}

/// What the server sent.
#[derive(Debug, PartialEq, Eq)]
pub enum Message {
    Text(String),
    /// The server closed the connection.
    Close,
}

pub struct Ws {
    stream: Box<dyn Duplex>,
    buf: Vec<u8>,
}

impl std::fmt::Debug for Ws {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Ws").finish_non_exhaustive()
    }
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0u8; N];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| io::Error::other("no randomness"))?;
    Ok(bytes)
}

fn accept_of(key: &str) -> String {
    STANDARD.encode(digest(
        &SHA1_FOR_LEGACY_USE_ONLY,
        format!("{key}{GUID}").as_bytes(),
    ))
}

/// Upgrades `stream` to a WebSocket at `path` on `host`, saying which Banana asks (`Banana-Client`). No `Origin` header
/// goes: the introducer refuses browsers.
pub fn connect(
    mut stream: Box<dyn Duplex>,
    host: &str,
    path: &str,
    client: &str,
    deadline: Instant,
) -> io::Result<Ws> {
    let key = STANDARD.encode(random::<16>()?);
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nBanana-Client: {client}\r\n\r\n"
    );
    stream.write_all(request.as_bytes())?;
    stream.flush()?;
    let mut answer = Vec::new();
    let mut chunk = [0u8; 1024];
    let end = loop {
        if let Some(at) = answer.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if answer.len() > MAX_ANSWER || Instant::now() >= deadline {
            return Err(ErrorKind::InvalidData.into());
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => answer.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e),
        }
    };
    let head = std::str::from_utf8(&answer[..end]).map_err(|_| ErrorKind::InvalidData)?;
    if !upgraded(head, &accept_of(&key)) {
        return Err(ErrorKind::ConnectionRefused.into());
    }
    Ok(Ws {
        stream,
        buf: answer[end..].to_vec(),
    })
}

/// Whether the server's answer is a plain upgrade for this key: 101, the right accept value, and no extension or
/// subprotocol Banana didn't ask for.
fn upgraded(head: &str, accept: &str) -> bool {
    let mut lines = head.split("\r\n");
    let Some(status) = lines.next() else {
        return false;
    };
    if !status.starts_with("HTTP/1.1 101") {
        return false;
    }
    let mut accepted = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        match name.as_str() {
            "sec-websocket-accept" => accepted = value == accept,
            "sec-websocket-extensions" | "sec-websocket-protocol" => return false,
            _ => {}
        }
    }
    accepted
}

impl Ws {
    pub fn set_read_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.stream.set_read_timeout(wait)
    }

    pub fn send_text(&mut self, text: &str) -> io::Result<()> {
        if text.len() > MAX_MESSAGE {
            return Err(ErrorKind::InvalidInput.into());
        }
        self.send_frame(0x1, text.as_bytes())
    }

    /// A client frame: always masked, as RFC 6455 asks.
    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> io::Result<()> {
        let mask = random::<4>()?;
        let mut frame = Vec::with_capacity(payload.len() + 8);
        frame.push(0x80 | opcode);
        match payload.len() {
            len @ 0..=125 => frame.push(0x80 | u8::try_from(len).unwrap_or(125)),
            len => {
                frame.push(0x80 | 126);
                frame.extend_from_slice(
                    &u16::try_from(len)
                        .map_err(|_| ErrorKind::InvalidInput)?
                        .to_be_bytes(),
                );
            }
        }
        frame.extend_from_slice(&mask);
        frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream.write_all(&frame)?;
        self.stream.flush()
    }

    /// Says goodbye at the WebSocket level. Errors don't matter: the connection ends either way.
    pub fn close(&mut self) {
        let _ = self.send_frame(0x8, &1000u16.to_be_bytes());
    }

    /// The next message, or `None` when one read brought no whole message. Pings are answered here.
    pub fn read_message(&mut self) -> io::Result<Option<Message>> {
        let mut read_once = false;
        loop {
            if let Some((opcode, payload, used)) = parse(&self.buf)? {
                self.buf.drain(..used);
                match opcode {
                    0x1 => {
                        let text =
                            String::from_utf8(payload).map_err(|_| ErrorKind::InvalidData)?;
                        return Ok(Some(Message::Text(text)));
                    }
                    0x8 => return Ok(Some(Message::Close)),
                    0x9 => self.send_frame(0xA, &payload)?,
                    0xA => {}
                    _ => return Err(ErrorKind::InvalidData.into()),
                }
                continue;
            }
            if read_once {
                return Ok(None);
            }
            read_once = true;
            let mut chunk = [0u8; 4096];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// One whole server frame at the start of `buf`: its opcode, payload and length, or `None` while it is incomplete.
fn parse(buf: &[u8]) -> io::Result<Option<(u8, Vec<u8>, usize)>> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let (first, second) = (buf[0], buf[1]);
    // Whole frames only, no reserved bits, and a server never masks.
    if first & 0x80 == 0 || first & 0x70 != 0 || second & 0x80 != 0 {
        return Err(ErrorKind::InvalidData.into());
    }
    let opcode = first & 0x0f;
    let (len, start) = match second & 0x7f {
        126 => {
            if buf.len() < 4 {
                return Ok(None);
            }
            (usize::from(u16::from_be_bytes([buf[2], buf[3]])), 4)
        }
        127 => return Err(ErrorKind::InvalidData.into()),
        len => (usize::from(len), 2),
    };
    let control = opcode >= 0x8;
    if len > MAX_MESSAGE || (control && len > 125) {
        return Err(ErrorKind::InvalidData.into());
    }
    if buf.len() < start + len {
        return Ok(None);
    }
    Ok(Some((
        opcode,
        buf[start..start + len].to_vec(),
        start + len,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accept_value_is_the_one_in_the_rfc() {
        // RFC 6455 section 1.3.
        assert_eq!(
            accept_of("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzZDEbPmo+0="
        );
    }

    #[test]
    fn only_a_plain_upgrade_for_this_key_counts() {
        let accept = accept_of("k");
        let ok = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        assert!(upgraded(&ok, &accept));
        assert!(!upgraded(&ok.replace("101", "200"), &accept));
        assert!(!upgraded(&ok.replace(&accept, "other"), &accept));
        let extra = ok.replace(
            "\r\n\r\n",
            "\r\nSec-WebSocket-Extensions: permessage-deflate\r\n\r\n",
        );
        assert!(!upgraded(&extra, &accept));
    }

    #[test]
    fn server_frames_are_read_only_in_their_plain_form() {
        assert_eq!(parse(b"\x81\x02hi").unwrap(), Some((1, b"hi".to_vec(), 4)));
        assert_eq!(parse(b"\x81\x05hi").unwrap(), None, "incomplete");
        let mut long = vec![0x81, 126, 0x01, 0x00];
        long.extend(vec![b'a'; 256]);
        assert_eq!(parse(&long).unwrap().map(|f| f.2), Some(260));
        for bad in [
            &b"\x01\x02hi"[..],            // a fragment
            b"\xc1\x02hi",                 // a reserved bit
            b"\x81\x82abcdhi",             // masked
            b"\x81\x7f\0\0\0\0\0\0\0\x02", // a 64-bit length
            b"\x89\x7e\x00\x80",           // a control frame over 125 bytes
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        let mut huge = vec![0x81, 126];
        huge.extend_from_slice(&u16::try_from(MAX_MESSAGE + 1).unwrap().to_be_bytes());
        assert!(parse(&huge).is_err());
    }
}
