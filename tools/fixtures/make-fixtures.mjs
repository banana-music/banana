#!/usr/bin/env node
// Generates the Wave 5 local-music test fixtures.
//
// All audio is synthesized from a 440 Hz sine wave by this script. WAV files
// are written by the pure Node RIFF writer below; every other audio format,
// plus cover64.jpg, is encoded locally with ffmpeg. No network access.
//
// Usage:
//   node tools/fixtures/make-fixtures.mjs [--out <dir>]
//
// Default output: crates/banana-library/tests/fixtures

import { spawnSync } from 'node:child_process';
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { deflateSync } from 'node:zlib';

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(SCRIPT_DIR, '..', '..');
const DEFAULT_OUT = resolve(REPO_ROOT, 'crates', 'banana-library', 'tests', 'fixtures');

// Total fixture budget from the Wave 5 plan (400 KB).
const TOTAL_BYTES_LIMIT = 400 * 1024;

const TITLE = '440 Hz Tone';
const ARTIST = 'Banana Synth';
const ALBUM = 'Test Fixtures';
const GOOD_TAGS = { title: TITLE, artist: ARTIST, album: ALBUM };

// 1 s, 440 Hz. Encoded formats use 44.1 kHz mono 16-bit unless noted.
const SR = 44100;
const HZ = 440;
const AMPLITUDE = 4096; // ffmpeg sine default: 1/8 full scale

// Hostile-tag fixtures only exercise tag hygiene, so they use 8 kHz mono
// to keep the total fixture size small while staying valid lossless audio.
const HOSTILE_SR = 8000;
const HOSTILE_ARTIST = `Long Artist ${'x'.repeat(500)}`;
const EVIL_GENRE = `"><img src=x onerror=alert(1)>`;
const LONG_TITLE = (`<script>alert(1)</script>\u200f\u0001\u0007\u001b${'A'.repeat(5000)}`).slice(0, 5000);

// Bitrates are deliberately modest: the source is a pure sine, and the whole
// fixture set must stay under 400 KB.
const AAC_BITRATE = '32k';
const MP3_BITRATE = '32k';
const OPUS_BITRATE = '24k';
const VORBIS_QUALITY = '-1';

// ---------------------------------------------------------------------------
// Small pure-Node writers: WAV (RIFF), PNG, and hostile bytes
// ---------------------------------------------------------------------------

function synthSamples(sampleRate, channels, secs, hz) {
  const frames = Math.round(sampleRate * secs);
  const out = Buffer.alloc(frames * channels * 2);
  let offset = 0;
  for (let i = 0; i < frames; i += 1) {
    const sample = Math.round(Math.sin((2 * Math.PI * hz * i) / sampleRate) * AMPLITUDE);
    for (let c = 0; c < channels; c += 1) {
      out.writeInt16LE(sample, offset);
      offset += 2;
    }
  }
  return out;
}

function infoSubchunk(id, text) {
  const data = Buffer.from(`${text}\0`, 'latin1');
  const padded = data.length + (data.length % 2);
  const chunk = Buffer.alloc(8 + padded);
  chunk.write(id, 0, 4, 'latin1');
  chunk.writeUInt32LE(data.length, 4);
  data.copy(chunk, 8);
  return chunk;
}

function writeWav(path, { sampleRate, channels, secs = 1, hz = HZ, info = null }) {
  const pcm = synthSamples(sampleRate, channels, secs, hz);
  const fmt = Buffer.alloc(8 + 16);
  fmt.write('fmt ', 0, 4, 'latin1');
  fmt.writeUInt32LE(16, 4);
  fmt.writeUInt16LE(1, 8); // PCM
  fmt.writeUInt16LE(channels, 10);
  fmt.writeUInt32LE(sampleRate, 12);
  fmt.writeUInt32LE(sampleRate * channels * 2, 16);
  fmt.writeUInt16LE(channels * 2, 20);
  fmt.writeUInt16LE(16, 22);

  let list = Buffer.alloc(0);
  if (info) {
    const chunks = [];
    if (info.title) chunks.push(infoSubchunk('INAM', info.title));
    if (info.artist) chunks.push(infoSubchunk('IART', info.artist));
    if (info.album) chunks.push(infoSubchunk('IPRD', info.album));
    const body = Buffer.concat(chunks);
    list = Buffer.alloc(12 + body.length);
    list.write('LIST', 0, 4, 'latin1');
    list.writeUInt32LE(4 + body.length, 4);
    list.write('INFO', 8, 4, 'latin1');
    body.copy(list, 12);
  }

  const dataHeader = Buffer.alloc(8);
  dataHeader.write('data', 0, 4, 'latin1');
  dataHeader.writeUInt32LE(pcm.length, 4);
  const riffSize = 4 + fmt.length + list.length + dataHeader.length + pcm.length;
  const riff = Buffer.alloc(12);
  riff.write('RIFF', 0, 4, 'latin1');
  riff.writeUInt32LE(riffSize, 4);
  riff.write('WAVE', 8, 4, 'latin1');

  writeFileSync(path, Buffer.concat([riff, fmt, list, dataHeader, pcm]));
}

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) {
      c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) {
    c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typed = Buffer.concat([Buffer.from(type, 'latin1'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(typed), 0);
  return Buffer.concat([len, typed, crc]);
}

function solidPng(width, height, [r, g, b]) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // color type: RGB
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;
  const row = Buffer.alloc(1 + width * 3);
  for (let x = 0; x < width; x += 1) {
    row[1 + x * 3] = r;
    row[2 + x * 3] = g;
    row[3 + x * 3] = b;
  }
  const raw = Buffer.alloc(row.length * height);
  for (let y = 0; y < height; y += 1) row.copy(raw, y * row.length);
  const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  return Buffer.concat([
    signature,
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', deflateSync(raw, { level: 9 })),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
}

// Nested MP4-style boxes whose payloads are deterministic garbage.
function atom(type, payload) {
  const header = Buffer.alloc(8);
  header.writeUInt32BE(8 + payload.length, 0);
  header.write(type, 4, 4, 'latin1');
  return Buffer.concat([header, payload]);
}

function makeGarbageM4a() {
  const ftyp = atom('ftyp', Buffer.from('isom\0\0\x02\0isomiso2mp41', 'latin1'));
  const garbage = Buffer.alloc(48);
  for (let i = 0; i < garbage.length; i += 1) garbage[i] = (0xde + i * 37) & 0xff;
  const inner = atom('stsd', Buffer.concat([Buffer.alloc(4), garbage]));
  const nested = atom('stbl', atom('minf', atom('mdia', atom('trak', inner))));
  const moov = atom('moov', Buffer.concat([nested, Buffer.from('\x00\x00\x00\x00junkjunk', 'latin1')]));
  return Buffer.concat([ftyp, moov]);
}

// ID3v2.3 tag whose APIC frame claims a 20 MB picture in a tiny file.
function makeLyingApicMp3() {
  const claimedPicture = 20_000_000;
  const pictureBody = Buffer.concat([
    Buffer.from([0]), // text encoding: ISO-8859-1
    Buffer.from('image/png\0', 'latin1'),
    Buffer.from([3]), // front cover
    Buffer.from([0]), // empty description
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    Buffer.alloc(24, 0x41),
  ]);
  const frameHeader = Buffer.alloc(10);
  frameHeader.write('APIC', 0, 4, 'latin1');
  frameHeader.writeUInt32BE(claimedPicture, 4);
  frameHeader.writeUInt16BE(0, 8);

  const tagBody = Buffer.concat([frameHeader, pictureBody]);
  const tagSize = tagBody.length;
  const header = Buffer.alloc(10);
  header.write('ID3', 0, 3, 'latin1');
  header[3] = 0x03; // ID3v2.3
  header[4] = 0x00;
  header[5] = 0x00;
  header[6] = (tagSize >> 21) & 0x7f;
  header[7] = (tagSize >> 14) & 0x7f;
  header[8] = (tagSize >> 7) & 0x7f;
  header[9] = tagSize & 0x7f;
  return Buffer.concat([header, tagBody]);
}

// ---------------------------------------------------------------------------
// Ogg cover injection: ffmpeg's ogg muxer does not accept an attached-picture
// stream, so for Vorbis and Opus we add a METADATA_BLOCK_PICTURE comment to
// the comment header packet (page 1) in pure Node. The packet stays on one
// page, so later page sequence numbers and CRCs do not change.
// ---------------------------------------------------------------------------

const OGG_CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i += 1) {
    let r = i << 24;
    for (let k = 0; k < 8; k += 1) {
      r = r & 0x80000000 ? ((r << 1) ^ 0x04c11db7) >>> 0 : (r << 1) >>> 0;
    }
    table[i] = r;
  }
  return table;
})();

function oggCrc(page) {
  let crc = 0;
  for (let i = 0; i < page.length; i += 1) {
    crc = (OGG_CRC_TABLE[((crc >>> 24) ^ page[i]) & 0xff] ^ (crc << 8)) >>> 0;
  }
  return crc >>> 0;
}

function metadataBlockPictureComment(png, width, height) {
  const mime = Buffer.from('image/png', 'latin1');
  const head = Buffer.alloc(32);
  head.writeUInt32BE(3, 0); // picture type: front cover
  head.writeUInt32BE(mime.length, 4);
  head.writeUInt32BE(0, 8); // description length (empty description)
  head.writeUInt32BE(width, 12);
  head.writeUInt32BE(height, 16);
  head.writeUInt32BE(24, 20); // color depth
  head.writeUInt32BE(0, 24); // colors used
  head.writeUInt32BE(png.length, 28);
  const block = Buffer.concat([head.subarray(0, 8), mime, head.subarray(8), png]);
  return `METADATA_BLOCK_PICTURE=${block.toString('base64')}`;
}

function lacingFor(length) {
  const out = [];
  let n = length;
  while (n >= 255) {
    out.push(255);
    n -= 255;
  }
  out.push(n);
  return out;
}

function buildOggPage({ flags, granule, serial, seq, packets }) {
  const lacing = [];
  for (const packet of packets) lacing.push(...lacingFor(packet.length));
  if (lacing.length > 255) throw new Error('ogg page needs more than 255 segments');
  const body = Buffer.concat(packets);
  if (body.length > 65025) throw new Error('ogg page body too large');
  const page = Buffer.alloc(27 + lacing.length + body.length);
  page.write('OggS', 0, 4, 'latin1');
  page[4] = 0;
  page[5] = flags;
  page.writeBigUInt64LE(granule, 6);
  page.writeUInt32LE(serial, 14);
  page.writeUInt32LE(seq, 18);
  page.writeUInt32LE(0, 22);
  page[26] = lacing.length;
  for (let i = 0; i < lacing.length; i += 1) page[27 + i] = lacing[i];
  body.copy(page, 27 + lacing.length);
  page.writeUInt32LE(oggCrc(page), 22);
  return page;
}

function addOggComment(packet, comment, kind) {
  let pos;
  if (kind === 'opus') {
    pos = 8; // "OpusTags"
  } else {
    pos = 7; // 0x03 + "vorbis"
  }
  const vendorLen = packet.readUInt32LE(pos);
  pos += 4 + vendorLen;
  const count = packet.readUInt32LE(pos);
  pos += 4;
  const comments = [];
  for (let i = 0; i < count; i += 1) {
    const len = packet.readUInt32LE(pos);
    comments.push(packet.subarray(pos, pos + 4 + len));
    pos += 4 + len;
  }
  // Vorbis keeps a one-byte framing bit after the comment list; Opus does not.
  const tail = packet.subarray(pos);
  const newComment = Buffer.from(comment, 'utf8');
  const newLen = Buffer.alloc(4);
  newLen.writeUInt32LE(newComment.length, 0);
  const newCount = Buffer.alloc(4);
  newCount.writeUInt32LE(count + 1, 0);
  // Rebuild header: magic+vendor, new count, comments, new comment, tail.
  const vendorStart = kind === 'opus' ? 8 : 7;
  const vendorEnd = (() => {
    let p = vendorStart;
    const vl = packet.readUInt32LE(p);
    return p + 4 + vl;
  })();
  return Buffer.concat([
    packet.subarray(0, vendorEnd),
    newCount,
    ...comments,
    newLen,
    newComment,
    tail,
  ]);
}

function injectOggCover(path, png, width, height) {
  const buf = readFileSync(path);
  const pages = [];
  let p = 0;
  while (p < buf.length) {
    if (buf.toString('latin1', p, p + 4) !== 'OggS') throw new Error(`bad Ogg page at ${p} in ${path}`);
    const segs = buf[p + 26];
    let bodyLen = 0;
    for (let i = 0; i < segs; i += 1) bodyLen += buf[p + 27 + i];
    const head = p + 27 + segs;
    pages.push({
      flags: buf[p + 5],
      granule: buf.readBigUInt64LE(p + 6),
      serial: buf.readUInt32LE(p + 14),
      seq: buf.readUInt32LE(p + 18),
      segs,
      body: buf.subarray(head, head + bodyLen),
      raw: buf.subarray(p, head + bodyLen),
      start: p,
    });
    p = head + bodyLen;
  }
  if (pages.length < 2) throw new Error(`Ogg file too short: ${path}`);
  const magic = pages[0].body.toString('latin1', 0, 8);
  const isOpus = magic.startsWith('OpusHead');
  const kind = isOpus ? 'opus' : 'vorbis';
  if (!isOpus && !magic.startsWith('\u0001vorbis')) throw new Error(`unknown Ogg codec in ${path}`);

  const headerPage = pages[1];
  const body = headerPage.body;
  // Split page 1 into packets using its lacing table.
  const lace = [];
  {
    let segAt = headerPage.start + 27;
    for (let i = 0; i < headerPage.segs; i += 1) lace.push(buf[segAt + i]);
  }
  const packets = [];
  let off = 0;
  let len = 0;
  for (const v of lace) {
    len += v;
    if (v < 255) {
      packets.push(body.subarray(off, off + len));
      off += len;
      len = 0;
    }
  }
  if (len !== 0 || off !== body.length) throw new Error(`unexpected Ogg page 1 packet layout in ${path}`);

  const comment = metadataBlockPictureComment(png, width, height);
  const newPackets = packets.map((packet, index) => (index === 0 ? addOggComment(packet, comment, kind) : packet));
  const newHeaderPage = buildOggPage({
    flags: headerPage.flags,
    granule: headerPage.granule,
    serial: headerPage.serial,
    seq: headerPage.seq,
    packets: newPackets,
  });
  const rebuilt = Buffer.concat([
    pages[0].raw,
    newHeaderPage,
    ...pages.slice(2).map((pg) => pg.raw),
  ]);
  writeFileSync(path, rebuilt);
}

// ---------------------------------------------------------------------------
// ffmpeg / ffprobe helpers
// ---------------------------------------------------------------------------

function run(cmd, args) {
  const result = spawnSync(cmd, args, { encoding: 'utf8', windowsHide: true });
  if (result.error) throw new Error(`${cmd} failed to start: ${result.error.message}`);
  if (result.status !== 0) {
    throw new Error(`${cmd} exited ${result.status}\n${result.stderr || ''}`);
  }
  return result;
}

function ffmpegVersionLine() {
  const result = run('ffmpeg', ['-hide_banner', '-version']);
  return result.stdout.split(/\r?\n/)[0].trim();
}

// Every ffmpeg invocation in this generator goes through here so the README
// can print the exact commands. `-fflags +bitexact`, `-flags:a +bitexact`,
// `-flags:v +bitexact` and `-map_metadata -1` keep output reproducible and
// strip creation_time / encoder strings.
let commandOut = '';
let commandWork = '';
let recordedCommands = [];

function encode({ input, cover = null, output, codecArgs, tags = null, extraArgs = [], audioFlags = [] }) {
  const args = ['-hide_banner', '-loglevel', 'error', '-y', '-i', input];
  if (cover) args.push('-i', cover);
  args.push('-map', '0:a');
  if (cover) args.push('-map', '1:v');
  args.push('-map_metadata', '-1', '-map_chapters', '-1');
  if (cover) args.push('-c:v', 'png', '-disposition:v:0', 'attached_pic');
  else args.push('-vn');
  args.push(...codecArgs);
  if (tags) {
    for (const key of ['title', 'artist', 'album', 'genre']) {
      if (tags[key] !== undefined) args.push('-metadata', `${key}=${tags[key]}`);
    }
  }
  args.push(...audioFlags);
  args.push('-fflags', '+bitexact', '-flags:a', '+bitexact', '-flags:v', '+bitexact');
  args.push(...extraArgs);
  args.push(output);
  run('ffmpeg', args);
  recordedCommands.push(['ffmpeg', ...args.map(showArg)]);
}

function showArg(arg) {
  const a = arg
    .split(commandWork)
    .join('$TMP')
    .split(commandOut)
    .join('$OUT')
    .replaceAll('\\', '/');
  const eq = a.indexOf('=');
  if (eq > 0) {
    const k = a.slice(0, eq);
    const v = a.slice(eq + 1);
    if (k === 'title' && v === LONG_TITLE) return 'title="$LONG_TITLE"';
    if (k === 'genre' && v === EVIL_GENRE) return 'genre="$EVIL_GENRE"';
    if (k === 'artist' && v === HOSTILE_ARTIST) return 'artist="$HOSTILE_ARTIST"';
    if (k === 'title' && v === TITLE) return 'title="$T"';
    if (k === 'artist' && v === ARTIST) return 'artist="$A"';
    if (k === 'album' && v === ALBUM) return 'album="$L"';
  }
  if (/^[A-Za-z0-9_./:=+@%,$-]+$/.test(a)) return a;
  return JSON.stringify(a);
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

function parseArgs(argv) {
  let out = DEFAULT_OUT;
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--out') {
      if (!argv[i + 1]) throw new Error('--out needs a directory');
      out = resolve(argv[i + 1]);
      i += 1;
    } else if (argv[i].startsWith('--out=')) {
      out = resolve(argv[i].slice('--out='.length));
    } else {
      throw new Error(`unknown argument: ${argv[i]}`);
    }
  }
  return { out };
}

function main() {
  const { out } = parseArgs(process.argv.slice(2));
  const versionLine = ffmpegVersionLine();
  const probeLine = ffprobeVersionLine();
  const work = mkdtempSync(join(tmpdir(), 'banana-w5t-'));
  commandOut = out;
  commandWork = work;
  recordedCommands = [];
  const remember = (cmd) => {
    if (cmd) recordedCommands.push(cmd);
  };

  try {
    for (const sub of ['good', 'hostile', 'art']) {
      mkdirSync(join(out, sub), { recursive: true });
    }

    // Source WAVs synthesized in the scratch directory.
    const src44 = join(work, 'src_44100_mono.wav');
    const src48s = join(work, 'src_48000_stereo.wav');
    const srcHostile = join(work, 'src_8000_mono.wav');
    writeWav(src44, { sampleRate: SR, channels: 1 });
    writeWav(src48s, { sampleRate: 48000, channels: 2 });
    writeWav(srcHostile, { sampleRate: HOSTILE_SR, channels: 1 });

    const coverPng = join(out, 'art', 'cover64.png');
    const coverJpg = join(out, 'art', 'cover64.jpg');
    const widePng = join(out, 'art', 'too_wide.png');
    writeFileSync(coverPng, solidPng(64, 64, [232, 163, 61]));
    writeFileSync(widePng, solidPng(4097, 1, [47, 107, 255]));
    remember(['ffmpeg', '-hide_banner', '-loglevel', 'error', '-y', '-i', 'art/cover64.png', '-frames:v', '1', '-map_metadata', '-1', '-c:v', 'mjpeg', '-q:v', '5', '-fflags', '+bitexact', '-flags:v', '+bitexact', 'art/cover64.jpg']);
    run('ffmpeg', [
      '-hide_banner', '-loglevel', 'error', '-y', '-i', coverPng, '-frames:v', '1',
      '-map_metadata', '-1', '-c:v', 'mjpeg', '-q:v', '5',
      '-fflags', '+bitexact', '-flags:v', '+bitexact', coverJpg,
    ]);

    // --- good/ -------------------------------------------------------------
    writeWav(join(out, 'good', 'tone.wav'), {
      sampleRate: SR,
      channels: 1,
      info: GOOD_TAGS,
    });
    writeWav(join(out, 'good', 'tone_48k_stereo.wav'), { sampleRate: 48000, channels: 2 });

    const goodFlac = join(out, 'good', 'tone.flac');
    remember(encode({
      input: src44,
      cover: coverPng,
      output: goodFlac,
      codecArgs: ['-c:a', 'flac', '-compression_level', '12'],
      tags: GOOD_TAGS,
    }));

    const goodMp3 = join(out, 'good', 'tone.mp3');
    remember(encode({
      input: src44,
      cover: coverPng,
      output: goodMp3,
      codecArgs: ['-c:a', 'libmp3lame', '-b:a', MP3_BITRATE, '-id3v2_version', '3', '-write_id3v1', '0'],
      tags: GOOD_TAGS,
    }));

    const goodAac = join(out, 'good', 'tone_aac.m4a');
    remember(encode({
      input: src44,
      cover: coverPng,
      output: goodAac,
      codecArgs: ['-c:a', 'aac', '-b:a', AAC_BITRATE],
      tags: GOOD_TAGS,
      extraArgs: ['-movflags', '+faststart'],
    }));

    const goodAlac = join(out, 'good', 'tone_alac.m4a');
    remember(encode({
      input: src44,
      cover: coverPng,
      output: goodAlac,
      codecArgs: ['-c:a', 'alac'],
      tags: GOOD_TAGS,
      extraArgs: ['-movflags', '+faststart'],
    }));

    const goodOgg = join(out, 'good', 'tone.ogg');
    remember(encode({
      input: src44,
      output: goodOgg,
      codecArgs: ['-c:a', 'libvorbis', '-q:a', VORBIS_QUALITY],
      tags: GOOD_TAGS,
    }));
    injectOggCover(goodOgg, readFileSync(coverPng), 64, 64);

    const goodOpus = join(out, 'good', 'tone.opus');
    remember(encode({
      input: src44,
      output: goodOpus,
      codecArgs: ['-c:a', 'libopus', '-b:a', OPUS_BITRATE],
      tags: GOOD_TAGS,
    }));
    injectOggCover(goodOpus, readFileSync(coverPng), 64, 64);

    const untaggedFlac = join(out, 'good', 'untagged.flac');
    remember(encode({
      input: src44,
      output: untaggedFlac,
      codecArgs: ['-c:a', 'flac', '-compression_level', '12'],
    }));

    // --- hostile/ ----------------------------------------------------------
    // A FLAC with a valid header (magic, STREAMINFO, Vorbis comment) and the
    // first part of an audio frame, cut short.
    const truncatedFlac = join(out, 'hostile', 'truncated.flac');
    writeFileSync(truncatedFlac, readFileSync(untaggedFlac).subarray(0, 1024));

    writeFileSync(join(out, 'hostile', 'lying_apic.mp3'), makeLyingApicMp3());
    writeFileSync(join(out, 'hostile', 'garbage.m4a'), makeGarbageM4a());
    copyFileSync(coverPng, join(out, 'hostile', 'png_named.flac'));
    writeFileSync(join(out, 'hostile', 'zero.flac'), Buffer.alloc(0));

    const longTitleFlac = join(out, 'hostile', 'long_title.flac');
    remember(encode({
      input: srcHostile,
      output: longTitleFlac,
      codecArgs: ['-c:a', 'flac', '-compression_level', '12'],
      tags: { title: LONG_TITLE, artist: ARTIST, album: ALBUM },
    }));

    const evilGenreFlac = join(out, 'hostile', 'evil_genre.flac');
    remember(encode({
      input: srcHostile,
      output: evilGenreFlac,
      codecArgs: ['-c:a', 'flac', '-compression_level', '12'],
      tags: { title: TITLE, artist: HOSTILE_ARTIST, album: ALBUM, genre: EVIL_GENRE },
    }));

    // --- manifest ----------------------------------------------------------
    // `tags` is the expected decoded tag set. For long_title.flac the 5,000
    // character title is described by length/prefix/markers instead of being
    // repeated in full; every other value is literal.
    const goodFormat = (path, format, codec, sampleRate, channels, tags = GOOD_TAGS, embeddedCover = true) => ({
      path,
      group: 'good',
      format,
      codec,
      sampleRate,
      channels,
      durationMs: 1000,
      expectedTags: tags,
      embeddedCover,
      hostile: null,
    });
    const art = (path, format, dimensions, hostile = null) => ({
      path,
      group: 'art',
      format,
      codec: null,
      sampleRate: null,
      channels: null,
      durationMs: null,
      expectedTags: {},
      dimensions,
      hostile,
    });

    const entries = [
      goodFormat('good/tone.wav', 'wav', 'pcm_s16le', SR, 1, GOOD_TAGS, false),
      goodFormat('good/tone.flac', 'flac', 'flac', SR, 1),
      goodFormat('good/tone.mp3', 'mp3', 'mp3', SR, 1),
      goodFormat('good/tone_aac.m4a', 'm4a', 'aac', SR, 1),
      goodFormat('good/tone_alac.m4a', 'm4a', 'alac', SR, 1),
      goodFormat('good/tone.ogg', 'ogg', 'vorbis', SR, 1),
      goodFormat('good/tone.opus', 'ogg', 'opus', 48000, 1),
      goodFormat('good/untagged.flac', 'flac', 'flac', SR, 1, {}, false),
      goodFormat('good/tone_48k_stereo.wav', 'wav', 'pcm_s16le', 48000, 2, {}, false),
      {
        path: 'hostile/truncated.flac',
        group: 'hostile',
        format: 'flac',
        codec: 'flac',
        sampleRate: SR,
        channels: 1,
        durationMs: 1000,
        expectedTags: {},
        hostile: 'Valid FLAC header cut to 1024 bytes mid-frame; no panic.',
      },
      {
        path: 'hostile/lying_apic.mp3',
        group: 'hostile',
        format: 'mp3',
        codec: null,
        sampleRate: null,
        channels: null,
        durationMs: null,
        expectedTags: {},
        hostile: 'ID3 APIC claims a 20 MB picture in 65 bytes; reject without honoring.',
      },
      {
        path: 'hostile/garbage.m4a',
        group: 'hostile',
        format: 'm4a',
        codec: null,
        sampleRate: null,
        channels: null,
        durationMs: null,
        expectedTags: {},
        hostile: 'Nested moov/trak/stbl garbage atoms; probe must fail cleanly.',
      },
      {
        path: 'hostile/png_named.flac',
        group: 'hostile',
        format: 'png',
        codec: null,
        sampleRate: null,
        channels: null,
        durationMs: null,
        expectedTags: {},
        hostile: 'PNG bytes named .flac; magic wins over extension.',
      },
      {
        path: 'hostile/zero.flac',
        group: 'hostile',
        format: null,
        codec: null,
        sampleRate: null,
        channels: null,
        durationMs: null,
        expectedTags: {},
        hostile: 'Zero-byte .flac; skip unreadable or unsupported.',
      },
      {
        path: 'hostile/long_title.flac',
        group: 'hostile',
        format: 'flac',
        codec: 'flac',
        sampleRate: HOSTILE_SR,
        channels: 1,
        durationMs: 1000,
        expectedTags: {
          titleLength: 5000,
          titlePrefix: '<script>alert(1)</script>',
          titleContains: ['\u200f', '\u0001', '\u0007', '\u001b'],
          artist: ARTIST,
          album: ALBUM,
        },
        hostile: 'Valid FLAC, 5,000 char title with script tag, RTL mark and control chars.',
      },
      {
        path: 'hostile/evil_genre.flac',
        group: 'hostile',
        format: 'flac',
        codec: 'flac',
        sampleRate: HOSTILE_SR,
        channels: 1,
        durationMs: 1000,
        expectedTags: { title: TITLE, artist: HOSTILE_ARTIST, album: ALBUM, genre: EVIL_GENRE },
        hostile: 'Valid FLAC with img-onerror genre and 512 char artist.',
      },
      art('art/cover64.png', 'png', { width: 64, height: 64 }),
      art('art/cover64.jpg', 'jpeg', { width: 64, height: 64 }),
      art(
        'art/too_wide.png',
        'png',
        { width: 4097, height: 1 },
        '4097 px wide PNG, one pixel over the 4096 px cap.',
      ),
    ];

    let total = 0;
    for (const entry of entries) {
      const full = join(out, ...entry.path.split('/'));
      total += statSync(full).size;
    }
    const manifest = {
      schema: 1,
      source: 'Synthesized 1 s 440 Hz sine wave; no recorded or copyrighted audio.',
      totalFixtureBytes: total,
      files: entries,
    };
    writeFileSync(join(out, 'manifest.json'), `${JSON.stringify(manifest)}\n`);

    writeReadme(out, { versionLine, commands: recordedCommands, total });

    // Report.
    const rows = [];
    for (const entry of entries) {
      rows.push(`${String(statSync(join(out, ...entry.path.split('/'))).size).padStart(7)}  ${entry.path}`);
    }
    for (const extra of ['manifest.json', 'README.md']) {
      rows.push(`${String(statSync(join(out, extra)).size).padStart(7)}  ${extra}`);
    }
    const grandTotal = rows.reduce((sum, row) => sum + Number(row.trim().split(/\s+/)[0]), 0);
    console.log(`${versionLine}`);
    console.log(`wrote ${out}`);
    console.log(rows.join('\n'));
    console.log(`total bytes (fixtures + manifest + README): ${grandTotal}`);
    console.log(`fixture bytes (manifest entry): ${total} / ${TOTAL_BYTES_LIMIT}`);
    if (grandTotal > TOTAL_BYTES_LIMIT) {
      throw new Error(`fixture directory is ${grandTotal} bytes, over the ${TOTAL_BYTES_LIMIT} byte limit`);
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

function ffprobeVersionLine() {
  const result = run('ffprobe', ['-hide_banner', '-version']);
  return result.stdout.split(/\r?\n/)[0].trim();
}

function writeReadme(out, { versionLine, commands, total }) {
  const f = (label, path) => `- \`${path}\`: ${label}`;
  const render = (args) => {
    const line = args.join(' ');
    return line
      .replaceAll('-hide_banner -loglevel error -y', '$F')
      .replaceAll('-map_metadata -1 -map_chapters -1', '$M')
      .replaceAll('-fflags +bitexact -flags:a +bitexact -flags:v +bitexact', '$X')
      .replaceAll('-i $TMP/src_44100_mono.wav -i $OUT/art/cover64.png -map 0:a -map 1:v', '$I44')
      .replaceAll('-i $TMP/src_44100_mono.wav -map 0:a $M -vn', '$I44n')
      .replaceAll('-i $TMP/src_8000_mono.wav -map 0:a $M -vn', '$I8n')
      .replaceAll('-c:v png -disposition:v:0 attached_pic', '$K');
  };
  const lines = [
    '# Banana Wave 5 audio fixtures',
    '',
    'Generated by `tools/fixtures/make-fixtures.mjs`. All audio is a synthesized 1 s 440 Hz sine; no recorded or copyrighted audio. Fixtures are committed, so tests need no ffmpeg, Node, or network.',
    '',
    '`manifest.json` holds `path`, `group`, `format`, `codec`, `sampleRate`, `channels`, `durationMs`, `expectedTags`, `hostile` (`null` or note); good entries add `embeddedCover`, art entries add `dimensions`. `long_title.flac` gives its 5,000 char title as `titleLength`, `titlePrefix`, `titleContains`.',
    '',
    '- `good/tone.wav`: 16-bit mono 44.1 kHz PCM, RIFF INFO tags',
    '- `good/tone.flac`: FLAC, tags + embedded 64x64 PNG cover',
    '- `good/tone.mp3`: 32 kbps mono MP3, ID3v2.3 tags + cover',
    '- `good/tone_aac.m4a`: AAC 32 kbps mono, tags + cover',
    '- `good/tone_alac.m4a`: ALAC, tags + cover',
    '- `good/tone.ogg`: Vorbis quality -1, tags + cover',
    '- `good/tone.opus`: Opus 24 kbps mono; expected unsupported',
    '- `good/untagged.flac`: FLAC without tags or cover',
    '- `good/tone_48k_stereo.wav`: 16-bit stereo 48 kHz PCM, no tags',
    '- `hostile/truncated.flac`: valid FLAC header cut at 1024 bytes',
    '- `hostile/lying_apic.mp3`: ID3 APIC claiming 20 MB in 65 bytes',
    '- `hostile/garbage.m4a`: nested garbage M4A atoms',
    '- `hostile/png_named.flac`: PNG bytes named `.flac`',
    '- `hostile/zero.flac`: zero bytes',
    '- `hostile/long_title.flac`: 8 kHz FLAC, 5,000 char hostile title',
    '- `hostile/evil_genre.flac`: 8 kHz FLAC, img-onerror genre, 512 char artist',
    '- `art/cover64.png`: 64x64 solid orange PNG (embedded in tagged files)',
    '- `art/cover64.jpg`: 64x64 JPEG from cover64.png',
    '- `art/too_wide.png`: 4097x1 solid PNG, over the 4096 px cap',
    '',
    '## Versions and regeneration',
    '',
    `- ${versionLine}`,
    '- Pure Node writers for WAV, PNG, ID3 and Ogg comments; no npm deps.',
    '- Regenerate from the repo root with ffmpeg full build on PATH: `node tools/fixtures/make-fixtures.mjs` or `--out <dir>`. No network; temp dir is deleted.',
    '- Node writes WAV, PNG, lying_apic.mp3 and garbage.m4a. ffmpeg encodes the rest from a Node-synthesized sine WAV. ffmpeg writes tone.ogg/tone.opus without cover (Ogg muxer rejects attached pictures); the generator adds the 64x64 PNG as a `METADATA_BLOCK_PICTURE` comment in Node. Fixture entries total ' + `${total} bytes; the whole fixture directory, including manifest.json and this README, stays under ` + `${TOTAL_BYTES_LIMIT} bytes (400 KB).`,
    '',
    '## Exact ffmpeg commands',
    '',
    'Run by the generator with `$TMP` (scratch dir holding `src_44100_mono.wav` and `src_8000_mono.wav`, synthesized 1 s mono 16-bit 440 Hz sines) and `$OUT` (this directory):',
    '',
    '```',
    'F="-hide_banner -loglevel error -y"',
    'M="-map_metadata -1 -map_chapters -1"',
    'K="-c:v png -disposition:v:0 attached_pic"',
    'X="-fflags +bitexact -flags:a +bitexact -flags:v +bitexact"',
    'I44="-i $TMP/src_44100_mono.wav -i $OUT/art/cover64.png -map 0:a -map 1:v"',
    'I44n="-i $TMP/src_44100_mono.wav -map 0:a $M -vn"',
    'I8n="-i $TMP/src_8000_mono.wav -map 0:a $M -vn"',
    'T="440 Hz Tone"; A="Banana Synth"; L="Test Fixtures"',
    '# $LONG_TITLE, $HOSTILE_ARTIST, $EVIL_GENRE are the exact constants in make-fixtures.mjs.',
    '```',
    '',
    '```',
    ...commands.map(render),
    '```',
    '',
  ];
  writeFileSync(join(out, 'README.md'), lines.join('\n'));
}

main();
