// The pure page modules: host data checks, library order, availability and settings text.
// These import nothing from the browser, so they run in Node as they are.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cleanLibrary, cleanIdentity, identKey, artPath } from '../../ui/js/logic/clean.js';
import { hostLibraryEntries, hostLibraryOrder, localLibraryIds, hostArtistOrder, HOST_COLLECTION_CAP } from '../../ui/js/logic/libraryOrder.js';
import { keyOk, reasonText } from '../../ui/js/logic/availability.js';
import { cleanSettings, scanLines } from '../../ui/js/logic/settingsModel.js';
import { parseColor, fallbackCover } from '../../ui/js/logic/color.js';
import { fmt, fmtTotal, plural, longDate, clamp } from '../../ui/js/logic/util.js';
import { localLibrary, localId } from './env.mjs';

// The page library model in miniature: the same Maps loadLibrary fills.
const asLib = data => ({ songs: new Map(data.songs.map(s => [s.id, s])), albums: new Map(data.albums.map(a => [a.id, a])) });

test('host library checks drop bad ids, identities, colours and artwork paths', () => {
  const lib = cleanLibrary({
    artists: [{ id: 'ar.ok', name: 'Ok', avatar: ['#112233', 'red', '#445566'] }, { id: '../x', name: 'Bad' }],
    songs: [
      { id: 'l.' + '0'.repeat(32), title: 'Kept', artistId: 'ar.ok', albumId: 'al.ok', durationMs: 1000, identity: { local: 'l.' + '0'.repeat(32) } },
      { id: 'l.bad', title: 'Bad identity', identity: { local: 'nope' } },
      { id: 'c1', title: 'Two keys', identity: { catalog: 'a', local: 'b' } }
    ],
    albums: [{ id: 'al.ok', title: 'Album', artistId: 'ar.ok', cover: ['orb', '#ffffff', 'url(x)'], art: '/art/../x.jpg', songIds: ['l.' + '0'.repeat(32), 'missing'] }],
    playlists: [{ id: 'pl."><x', title: 'Bad id' }]
  });
  assert.deepEqual(lib.artists.map(a => a.id), ['ar.ok']);
  assert.deepEqual(lib.artists[0].avatar, ['#112233', '#2A2620', '#445566']);
  assert.deepEqual(lib.songs.map(s => s.title), ['Kept']);
  assert.deepEqual(lib.albums[0].songIds, ['l.' + '0'.repeat(32)]);
  assert.deepEqual(lib.albums[0].cover, ['orb', '#ffffff', '#2A2620']);
  assert.equal(lib.albums[0].art, undefined);
  assert.deepEqual(lib.playlists, []);
  assert.equal(artPath('/art/' + 'a'.repeat(32) + '.png'), '/art/' + 'a'.repeat(32) + '.png');
  assert.equal(artPath('/art/' + 'A'.repeat(32) + '.png'), undefined);
  assert.equal(cleanIdentity({ catalog: 'x y' }), null);
  assert.equal(identKey({ local: 'l.1' }), 'l:l.1');
});

test('the local library lists albums in host order, then songs without an album', () => {
  const data = cleanLibrary(localLibrary([{ id: 'al.b', size: 2 }, { id: 'al.a', size: 3 }]));
  data.songs.push({ id: 'l.loose', title: 'Loose', identity: { local: 'l.loose' } });
  const lib = asLib(data);
  assert.deepEqual(localLibraryIds(lib), [1, 2, 3, 4, 5].map(localId).concat(['l.loose']));
  assert.deepEqual(hostLibraryOrder(lib), [1, 2, 3, 4, 5].map(localId));
  assert.deepEqual(hostArtistOrder(lib, 'ar.one'), [1, 2, 3, 4, 5].map(localId));
});

test('a trimmed album keeps visible start positions and full host positions apart', () => {
  // The host sent only 4 of the first album's 6 songs; all songs still arrived.
  const lib = asLib(cleanLibrary(localLibrary([{ id: 'al.long', size: 6, visible: 4 }, { id: 'al.next', size: 2 }])));
  const entries = hostLibraryEntries(lib);
  assert.deepEqual(entries.map(e => [e.at, e.full]), [[0, 0], [1, 1], [2, 2], [3, 3], [4, 6], [5, 7]]);
  assert.equal(entries[4].id, localId(7), 'the next album starts after the full length of the long one');
});

test('songs past the host collection cap are marked by their full position', () => {
  const lib = asLib(cleanLibrary(localLibrary([{ id: 'al.huge', size: HOST_COLLECTION_CAP + 1, visible: 3 }, { id: 'al.after', size: 1 }])));
  const entries = hostLibraryEntries(lib);
  assert.equal(HOST_COLLECTION_CAP, 5000);
  assert.deepEqual(entries.map(e => [e.at, e.full]), [[0, 0], [1, 1], [2, 2], [3, HOST_COLLECTION_CAP + 1]]);
  assert.deepEqual(entries.filter(e => e.full < HOST_COLLECTION_CAP).map(e => e.at), [0, 1, 2]);
});

test('queue entry keys and unavailable reasons', () => {
  assert.ok(keyOk(0) && keyOk(42));
  for (const k of [-1, 1.5, '3', null, undefined, 2 ** 53]) assert.ok(!keyOk(k), String(k));
  assert.equal(reasonText('fileMissing'), 'File not found');
  assert.equal(reasonText('onlyInCloud'), 'This song is only in the cloud. Download it in the Finder, then play it again.');
  assert.equal(reasonText('unsupportedFormat'), 'This format isn\'t supported');
  assert.equal(reasonText('decodeFailed'), 'Couldn\'t read this file');
  assert.equal(reasonText('outputUnavailable'), 'No audio output');
  assert.equal(reasonText('outputBusy'), 'Another app is using your sound output');
  assert.equal(reasonText('toString'), 'Unavailable');
  assert.equal(reasonText('somethingNew'), 'Unavailable');
});

test('host settings need every field, clamp the volume and treat zero as muted', () => {
  const base = { mode: 'local', keepInTray: true, mediaKeys: false, volume: 140.4, muted: false };
  assert.equal(cleanSettings({ ...base, volume: undefined }), null, 'volume is required');
  assert.equal(cleanSettings({ ...base, muted: 'no' }), null, 'muted is required');
  assert.equal(cleanSettings({ ...base, mode: 'cloud' }), null);
  const s = cleanSettings({ ...base, folders: ['C:\\Music', 7], scan: { state: 'idle', songs: 12, skipped: { unreadable: 1 } } });
  assert.equal(s.volume, 100);
  assert.deepEqual(s.folders, ['C:\\Music']);
  assert.deepEqual(s.scan, { state: 'idle', songs: 12, skipped: { unsupported: 0, unreadable: 1, overCap: 0 } });
  assert.equal(cleanSettings({ ...base, volume: 0 }).muted, true);
  assert.deepEqual(scanLines(s.scan), ['12 songs in your library', '1 file couldn\'t be read']);
  const denied = n => scanLines(cleanSettings({ ...base, scan: { state: 'idle', songs: 12, skipped: { unreadable: 1, denied: n } } }).scan);
  assert.deepEqual(denied(1), ['12 songs in your library', 'macOS didn\'t let Banana into 1 folder. Allow it in System Settings, Privacy & Security, Files & Folders. Then rescan.', '1 file couldn\'t be read']);
  assert.match(denied(2)[1], /^macOS didn't let Banana into 2 folders\. Allow them in /);
  assert.deepEqual(denied(0), ['12 songs in your library', '1 file couldn\'t be read']);
  const inCloud = n => scanLines(cleanSettings({ ...base, scan: { state: 'idle', songs: 12, skipped: { inCloud: n } } }).scan);
  assert.deepEqual(inCloud(1234), ['12 songs in your library', '1,234 songs are only in the cloud. Download them in the Finder, then rescan.']);
  assert.deepEqual(inCloud(1), ['12 songs in your library', '1 song is only in the cloud. Download it in the Finder, then rescan.']);
  assert.deepEqual(inCloud(0), ['12 songs in your library']);
  assert.deepEqual(scanLines({ state: 'scanning', found: 1234 }), ['Scanning… 1,234 songs found']);
  assert.deepEqual(scanLines(null), ['Not scanned yet']);
});

test('the playback format takes a device at up to 768 kHz and a file at up to 384 kHz', () => {
  const path = (sourceRate, streamRate) => cleanSettings({ mode: 'local', keepInTray: true, mediaKeys: true, volume: 100, muted: false,
    audioOutput: { devices: [], path: { sourceRate, streamRate, mode: 'shared' } } }).audioOutput.path;
  for (const rate of [8000, 48000, 384000, 384001, 705600, 768000]) assert.equal(path(44100, rate)?.streamRate, rate, 'a device at ' + rate);
  for (const rate of [7999, 768001, 44100.5, '48000', null, undefined]) assert.equal(path(44100, rate), null, 'no device at ' + rate);
  for (const rate of [8000, 96000, 384000]) assert.equal(path(rate, 768000)?.sourceRate, rate, 'a file at ' + rate);
  for (const rate of [7999, 384001, 768000, 44100.5, '48000', null, undefined]) assert.equal(path(rate, 48000), null, 'no file at ' + rate);
});

test('formatting and colour helpers', () => {
  assert.equal(fmt(61000), '1:01');
  assert.equal(fmtTotal(3 * 3600000 + 5 * 60000), '3 hr 5 min');
  assert.equal(plural(1, 'song', 'songs'), '1 song');
  assert.equal(longDate('2021'), '2021');
  assert.equal(longDate('2021-06-18'), '18 June 2021');
  assert.equal(clamp(120, 0, 100), 100);
  assert.deepEqual(parseColor('#FFD23F'), [255, 210, 63]);
  assert.deepEqual(parseColor('rgb(1, 2, 3)'), [1, 2, 3]);
  assert.equal(parseColor('url(x)'), null);
  assert.equal(fallbackCover('x')[0], 'blank');
});

test('a local song keeps its performer, and only a local song', () => {
  const id = 'l.' + '1'.repeat(32);
  const lib = cleanLibrary({
    artists: [{ id: 'ar.va', name: 'Various Artists' }],
    songs: [
      { id, title: 'One', artistId: 'ar.va', performer: 'Mira Vale', identity: { local: id } },
      { id: 'c1', title: 'Two', artistId: 'ar.va', performer: 'Nobody', identity: { catalog: 'c1' } }
    ]
  });
  assert.equal(lib.songs[0].performer, 'Mira Vale');
  assert.equal(lib.songs[0].artistId, 'ar.va');
  assert.equal(lib.songs[1].performer, undefined);
});
