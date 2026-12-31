//! Takes `soloist.exe` out of the zip the listener downloaded from Spotify, so that nobody has to unpack it by hand. For a
//! Mac it is `soloist`, out of a `.tar.gz`.
//!
//! Only that one file is read, and it is written to a fixed place in Banana's folder, so the names in the archive
//! decide nothing. Stored and deflated entries are read; anything else is refused.

use std::io::{self, Read};

use flate2::Crc;
use flate2::read::{DeflateDecoder, GzDecoder};

/// The largest download taken in. Spotify's zip is about 10 MB.
pub const MAX_ZIP: u64 = 100 * 1024 * 1024;
/// The largest `soloist.exe` taken out. Spotify's is about 23 MB.
const MAX_EXE: u64 = 200 * 1024 * 1024;
const EXE: &str = "soloist.exe";
/// The program for a Mac. Spotify's is about 26 MB.
const MAC_PROGRAM: &[u8] = b"soloist";
/// The largest `.tar`: the program, and 16 MB for the texts next to it.
const MAX_TAR: u64 = MAX_EXE + 16 * 1024 * 1024;
/// A tar is made of blocks of this size.
const BLOCK: usize = 512;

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

/// The bytes of a Mac's `soloist` in what the listener downloaded: Spotify's `.tar.gz`, the `.tar` that Safari can leave of
/// it, or the program itself, when somebody unpacked it already. The signature says later whether it is Spotify's.
pub fn mac_program(download: Vec<u8>) -> io::Result<Vec<u8>> {
    // The first bytes of a program for a Mac.
    if download.starts_with(&[0xCF, 0xFA, 0xED, 0xFE]) {
        return Ok(download);
    }
    if !download.starts_with(&[0x1F, 0x8B]) {
        return in_tar(&download);
    }
    let mut tar = Vec::new();
    GzDecoder::new(&download[..])
        .take(MAX_TAR + 1)
        .read_to_end(&mut tar)?;
    if tar.len() as u64 > MAX_TAR {
        return Err(bad("too large"));
    }
    in_tar(&tar)
}

/// The one plain file named `soloist` in a tar, in whatever folder. A tar with a link, a device, a name that leads out of
/// its folder, a second `soloist`, or anything that gives a file another name or size later is refused as a whole.
fn in_tar(tar: &[u8]) -> io::Result<Vec<u8>> {
    let mut found = None;
    let mut at = 0;
    loop {
        let header = tar.get(at..at + BLOCK).ok_or_else(|| bad("cut short"))?;
        if header.iter().all(|&byte| byte == 0) {
            break;
        }
        // The sum of the header, with spaces in the place of the sum itself.
        let sum = header.iter().enumerate().map(|(i, &byte)| match i {
            148..156 => 32,
            _ => u64::from(byte),
        });
        if &header[257..262] != b"ustar" || octal(&header[148..156])? != sum.sum::<u64>() {
            return Err(bad("not a tar archive"));
        }
        let size = octal(&header[124..136])?;
        if size > MAX_EXE {
            return Err(bad("too large"));
        }
        let start = at + BLOCK;
        let size = usize::try_from(size).map_err(|_| bad("too large"))?;
        let data = tar
            .get(start..start + size)
            .ok_or_else(|| bad("cut short"))?;
        at = start + size.next_multiple_of(BLOCK);
        // What stands before the name, for a long one, and the name.
        let parts = [text(&header[345..500]), text(&header[..100])];
        let mut names = parts.iter().flat_map(|part| part.split(|&b| b == b'/'));
        if parts.iter().any(|part| part.starts_with(b"/")) || names.any(|name| name == b"..") {
            return Err(bad("a name that leads out of the archive"));
        }
        match header[156] {
            0 | b'0' => {
                let name = parts[1].rsplit(|&b| b == b'/').next();
                if name == Some(MAC_PROGRAM) && found.replace(data).is_some() {
                    return Err(bad("two programs"));
                }
            }
            b'5' => {}
            // Notes about the next file, such as its date to the nanosecond.
            b'x' | b'g' if !says(data, b"path=") && !says(data, b"size=") => {}
            _ => return Err(bad("something else than a file or a folder")),
        }
    }
    found
        .map(<[u8]>::to_vec)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no soloist in the archive"))
}

fn says(notes: &[u8], what: &[u8]) -> bool {
    notes.windows(what.len()).any(|part| part == what)
}

/// A text field of a tar header, up to its first zero byte.
fn text(field: &[u8]) -> &[u8] {
    field.split(|&byte| byte == 0).next().unwrap_or_default()
}

/// A number field of a tar header: octal digits, with spaces or zero bytes around them.
fn octal(field: &[u8]) -> io::Result<u64> {
    std::str::from_utf8(field)
        .ok()
        .map(|digits| digits.trim_matches([' ', '\0']))
        .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|digits| u64::from_str_radix(digits, 8).ok())
        .ok_or_else(|| bad("a number that is none"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::{DeflateEncoder, GzEncoder};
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

    /// What the listener downloads on this system, with these files in it.
    pub(crate) fn download(files: &[(&str, &[u8])]) -> Vec<u8> {
        if cfg!(target_os = "macos") {
            return gz(&tar(files));
        }
        let entries: Vec<_> = files
            .iter()
            .map(|(name, data)| (*name, *data, true))
            .collect();
        zip(&entries)
    }

    fn gz(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    /// One entry of a tar. `size` is what its header says about `data`.
    fn entry(kind: u8, name: &str, size: usize, data: &[u8]) -> Vec<u8> {
        let mut block = vec![0; BLOCK];
        block[..name.len()].copy_from_slice(name.as_bytes());
        block[100..108].copy_from_slice(b"0000755\0");
        block[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
        block[156] = kind;
        block[257..265].copy_from_slice(b"ustar\x0000");
        block.extend_from_slice(data);
        block.resize(BLOCK + data.len().next_multiple_of(BLOCK), 0);
        sealed(block)
    }

    /// Writes the sum of its header into an entry.
    fn sealed(mut entry: Vec<u8>) -> Vec<u8> {
        entry[148..156].fill(b' ');
        let sum: u64 = entry[..BLOCK].iter().map(|&byte| u64::from(byte)).sum();
        entry[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        entry
    }

    fn file(name: &str, data: &[u8]) -> Vec<u8> {
        entry(b'0', name, data.len(), data)
    }

    fn closed(entries: &[Vec<u8>]) -> Vec<u8> {
        [entries.concat(), vec![0; 2 * BLOCK]].concat()
    }

    fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
        let entries: Vec<_> = files.iter().map(|(name, data)| file(name, data)).collect();
        closed(&entries)
    }

    #[test]
    fn a_macs_soloist_comes_out_of_what_was_downloaded() {
        let program = b"\xCF\xFA\xED\xFE pretend program ".repeat(500);
        let files: [(&str, &[u8]); 3] = [
            ("CHANGELOG.md", b"# Soloist"),
            ("soloist", &program),
            ("THIRD_PARTY_LICENSES.txt", b"licences"),
        ];
        // Spotify's archive, the one that Safari unpacked halfway, and the program somebody unpacked by hand.
        for download in [gz(&tar(&files)), tar(&files), program.clone()] {
            assert_eq!(mac_program(download).unwrap(), program);
        }
        // In a folder, with a note of its date before it, and a file of a Mac next to it.
        let nested = closed(&[
            entry(b'5', "soloist/", 0, b""),
            file("soloist/._soloist", b"notes"),
            entry(
                b'x',
                "PaxHeader/soloist",
                28,
                b"28 mtime=1766685600.123456\n",
            ),
            entry(0, "soloist/soloist", 3, b"one"),
        ]);
        assert_eq!(mac_program(nested).unwrap(), b"one");
    }

    #[test]
    fn a_tar_that_is_not_what_it_says_is_refused() {
        let good = || file("soloist", b"program");
        assert_eq!(mac_program(closed(&[good()])).unwrap(), b"program");
        let refused = |what: &str, download: Vec<u8>| {
            let packed = gz(&download);
            for download in [download, packed] {
                let answer = mac_program(download).unwrap_err();
                assert_ne!(answer.kind(), io::ErrorKind::NotFound, "{what}: {answer}");
            }
        };
        for (kind, what) in [
            (b'1', "a hard link"),
            (b'2', "a link"),
            (b'3', "a device"),
            (b'6', "a pipe"),
            (b'L', "a long name of GNU tar"),
            (b'S', "a file with holes"),
        ] {
            refused(what, closed(&[entry(kind, "soloist", 0, b"")]));
            refused(what, closed(&[entry(kind, "other", 0, b""), good()]));
        }
        for name in ["../soloist", "a/../../soloist", "/soloist", ".."] {
            refused(name, closed(&[file(name, b"program")]));
            refused(name, closed(&[good(), file(name, b"")]));
        }
        let mut long = file("soloist", b"program");
        long[345..347].copy_from_slice(b"..");
        refused("a way out before the name", closed(&[sealed(long)]));
        refused("two programs", closed(&[good(), file("a/soloist", b"")]));
        for note in ["15 path=soloist\n", "10 size=9\n"] {
            let note = entry(b'x', "note", note.len(), note.as_bytes());
            refused("a note with another name or size", closed(&[note, good()]));
        }

        refused(
            "more than there is",
            closed(&[entry(b'0', "soloist", 9999, b"program")]),
        );
        refused(
            "much more",
            closed(&[entry(b'0', "soloist", 0o777_7777_7777, b"")]),
        );
        let mut binary = good();
        binary[124..136].copy_from_slice(b"\x80\0\0\0\0\0\0\0\0\0\0\x07");
        refused("a size that is no digits", closed(&[sealed(binary)]));
        // The number of its owner, which nothing else here looks at.
        let mut changed = good();
        changed[108] = b'1';
        refused("a header that was changed", closed(&[changed]));
        refused("no end", good());
        refused("half an entry", good()[..BLOCK + 3].to_vec());
        refused("no tar", vec![b'a'; 3 * BLOCK]);
        refused("nothing", Vec::new());

        // Damaged on the way.
        let mut damaged = gz(&closed(&[good()]));
        let end = damaged.len() - 6;
        damaged[end] ^= 0xFF;
        assert!(mac_program(damaged).is_err());
        let none = mac_program(closed(&[file("readme.txt", b"hi")])).unwrap_err();
        assert_eq!(none.kind(), io::ErrorKind::NotFound);
    }

    /// More than the limits never fills the memory: the program has one, and so has what a small `.tar.gz` unpacks to.
    #[test]
    fn a_tar_larger_than_any_soloist_is_refused() {
        let size = usize::try_from(MAX_EXE).unwrap() + 1;
        let large = entry(b'0', "soloist", size, b"");
        assert!(
            mac_program(closed(&[large]))
                .unwrap_err()
                .to_string()
                .contains("large")
        );

        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        let texts = entry(b'0', "texts", 0, b"");
        let block = texts.repeat(2048);
        for _ in 0..=MAX_TAR / block.len() as u64 {
            encoder.write_all(&block).unwrap();
        }
        let packed = encoder.finish().unwrap();
        assert!((packed.len() as u64) < MAX_ZIP);
        assert!(
            mac_program(packed)
                .unwrap_err()
                .to_string()
                .contains("large")
        );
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

    /// The same for a Mac, when `BANANA_TEST_SOLOIST_TAR_GZ` names one.
    #[test]
    fn spotifys_own_tar_gz_gives_up_its_program() {
        let Some(path) = std::env::var_os("BANANA_TEST_SOLOIST_TAR_GZ") else {
            return;
        };
        let program = mac_program(std::fs::read(path).unwrap()).unwrap();
        assert!(program.starts_with(&[0xCF, 0xFA, 0xED, 0xFE]));
        assert!(program.len() > 1_000_000);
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
