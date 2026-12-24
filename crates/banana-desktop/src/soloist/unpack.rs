//! Takes `soloist.exe` out of the zip the listener downloaded from Spotify, so that nobody has to unpack it by hand.
//!
//! Only that one file is read, and it is written to a fixed place in Banana's folder, so the names in the archive
//! decide nothing. Stored and deflated entries are read; anything else is refused.

use std::io::{self, Read};

use flate2::Crc;
use flate2::read::DeflateDecoder;

/// The largest download taken in. Spotify's zip is about 10 MB.
pub const MAX_ZIP: u64 = 100 * 1024 * 1024;
/// The largest `soloist.exe` taken out. Spotify's is about 23 MB.
const MAX_EXE: u64 = 200 * 1024 * 1024;
const EXE: &str = "soloist.exe";

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

fn u16_at(bytes: &[u8], at: usize) -> io::Result<u16> {
    bytes
        .get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| bad("cut short"))
}

fn u32_at(bytes: &[u8], at: usize) -> io::Result<u32> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| bad("cut short"))
}

/// Whether `bytes` start like a zip archive.
pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04")
}

/// The bytes of `soloist.exe` in the archive, wherever it sits in it.
pub fn soloist_exe(zip: &[u8]) -> io::Result<Vec<u8>> {
    // The end-of-directory record is in the last 64 KiB plus its own 22 bytes.
    let from = zip.len().saturating_sub(22 + 0xFFFF);
    let end = (from..zip.len().saturating_sub(21))
        .rev()
        .find(|&at| zip[at..].starts_with(b"PK\x05\x06"))
        .ok_or_else(|| bad("not a zip archive"))?;
    let entries = u16_at(zip, end + 10)?;
    let mut at = u32_at(zip, end + 16)? as usize;
    for _ in 0..entries {
        if u32_at(zip, at)? != 0x0201_4b50 {
            return Err(bad("broken directory"));
        }
        let flags = u16_at(zip, at + 8)?;
        let method = u16_at(zip, at + 10)?;
        let crc = u32_at(zip, at + 16)?;
        let packed = u64::from(u32_at(zip, at + 20)?);
        let size = u64::from(u32_at(zip, at + 24)?);
        let name_len = usize::from(u16_at(zip, at + 28)?);
        let extra_len = usize::from(u16_at(zip, at + 30)?);
        let comment_len = usize::from(u16_at(zip, at + 32)?);
        let local = u32_at(zip, at + 42)? as usize;
        let name = zip
            .get(at + 46..at + 46 + name_len)
            .ok_or_else(|| bad("cut short"))?;
        at += 46 + name_len + extra_len + comment_len;
        let name = String::from_utf8_lossy(name);
        let file = name.rsplit(['/', '\\']).next().unwrap_or_default();
        if !file.eq_ignore_ascii_case(EXE) {
            continue;
        }
        if flags & 1 != 0 {
            return Err(bad("encrypted"));
        }
        if size > MAX_EXE || packed > MAX_ZIP {
            return Err(bad("too large"));
        }
        return read_entry(zip, local, method, packed, size, crc);
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "no soloist.exe in the archive",
    ))
}

fn read_entry(
    zip: &[u8],
    local: usize,
    method: u16,
    packed: u64,
    size: u64,
    crc: u32,
) -> io::Result<Vec<u8>> {
    if u32_at(zip, local)? != 0x0403_4b50 {
        return Err(bad("broken entry"));
    }
    let start =
        local + 30 + usize::from(u16_at(zip, local + 26)?) + usize::from(u16_at(zip, local + 28)?);
    let data = usize::try_from(packed)
        .ok()
        .and_then(|packed| zip.get(start..start.checked_add(packed)?))
        .ok_or_else(|| bad("cut short"))?;
    let mut out = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    match method {
        0 => out.extend_from_slice(data),
        8 => {
            DeflateDecoder::new(data)
                .take(size + 1)
                .read_to_end(&mut out)?;
        }
        _ => return Err(bad("packed in an unknown way")),
    }
    let mut check = Crc::new();
    check.update(&out);
    if out.len() as u64 != size || check.sum() != crc {
        return Err(bad("damaged"));
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;

    /// A zip with these entries, each stored (`false`) or deflated (`true`).
    pub(crate) fn zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut directory = Vec::new();
        for (name, data, deflate) in entries {
            let packed = if *deflate {
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(data).unwrap();
                encoder.finish().unwrap()
            } else {
                data.to_vec()
            };
            let mut crc = Crc::new();
            crc.update(data);
            let method: u16 = if *deflate { 8 } else { 0 };
            let offset = out.len() as u32;
            let sizes = |v: &mut Vec<u8>| {
                v.extend_from_slice(&crc.sum().to_le_bytes());
                v.extend_from_slice(&(packed.len() as u32).to_le_bytes());
                v.extend_from_slice(&(data.len() as u32).to_le_bytes());
                v.extend_from_slice(&(name.len() as u16).to_le_bytes());
                v.extend_from_slice(&0u16.to_le_bytes());
            };
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0]);
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 4]);
            sizes(&mut out);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&packed);
            directory.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            directory.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
            directory.extend_from_slice(&method.to_le_bytes());
            directory.extend_from_slice(&[0; 4]);
            sizes(&mut directory);
            // Comment length, disk, internal and external attributes.
            directory.extend_from_slice(&[0; 10]);
            directory.extend_from_slice(&offset.to_le_bytes());
            directory.extend_from_slice(name.as_bytes());
        }
        let start = out.len() as u32;
        out.extend_from_slice(&directory);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(directory.len() as u32).to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&[0; 2]);
        out
    }

    #[test]
    fn soloist_exe_comes_out_of_the_archive() {
        let exe = b"MZ pretend program ".repeat(500);
        for deflate in [false, true] {
            let archive = zip(&[
                ("CHANGELOG.md", b"# Soloist", deflate),
                ("soloist.exe", &exe, deflate),
                ("THIRD_PARTY_LICENSES.txt", b"licences", deflate),
            ]);
            assert!(is_zip(&archive));
            assert_eq!(soloist_exe(&archive).unwrap(), exe);
        }
        let nested = zip(&[("soloist_release/Soloist.EXE", b"MZ", true)]);
        assert_eq!(soloist_exe(&nested).unwrap(), b"MZ");
    }

    /// Spotify's own zip, when `BANANA_TEST_SOLOIST_ZIP` names one. It is only read.
    #[test]
    fn spotifys_own_zip_gives_up_its_program() {
        let Some(path) = std::env::var_os("BANANA_TEST_SOLOIST_ZIP") else {
            return;
        };
        let exe = soloist_exe(&std::fs::read(path).unwrap()).unwrap();
        assert!(exe.starts_with(b"MZ"));
        assert!(exe.len() > 1_000_000);
    }

    #[test]
    fn an_archive_without_soloist_or_with_a_damaged_one_is_refused() {
        let none = zip(&[("readme.txt", b"hi", false)]);
        assert_eq!(
            soloist_exe(&none).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let mut damaged = zip(&[("soloist.exe", b"MZ program", false)]);
        let at = damaged.windows(2).position(|w| w == b"MZ").unwrap();
        damaged[at + 3] ^= 0xFF;
        assert!(soloist_exe(&damaged).is_err());
        assert!(soloist_exe(b"MZ not a zip").is_err());
        assert!(!is_zip(b"MZ"));
    }
}
