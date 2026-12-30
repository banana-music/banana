// Item 46: pure local radio scoring, Start radio and Apple Similar artists mix menus, the documented-read mix wire,
// autoplay guards and Up next pick marks, and the SoundCloud unavailable state. All host and Apple data is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv, localId, localLibrary, eachSong } from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const { A, LIB, SET, onBridge, played } = await import('../../ui/js/host.js');
// The fake host never answers the first library and settings requests, so mark both as already received;
// host messages must not add catch-up requests to the calls these tests check.
LIB.got = true; SET.got = true;
const { Lib, S, H, song, store, loadLibrary, DEFAULT_SETTINGS } = await import('../../ui/js/state.js');
const { DEMO } = await import('../../ui/js/demo.js');
const { appleTrackId, AP } = await import('../../ui/js/apple.js');
const { songMenuItems, runSongPick } = await import('../../ui/js/actions.js');
const { renderNP } = await import('../../ui/js/player/nowplaying.js');
const { queueHtml } = await import('../../ui/js/player/fullscreen.js');
const { resetProviderState } = await import('../../ui/js/providers.js');
const { setRoute } = await import('../../ui/js/router.js');
const { localMix, LOCAL_MIX_LIMIT, LOCAL_MIX_PER_ARTIST } = await import('../../ui/js/logic/mix.js');
const { WIRE, cleanMix, cleanMixFailed, MIX_FAILURES } = await import('../../ui/js/logic/appleWire.js');
const { RADIO, resetRadioState, autoplayNotice, isAutoplayPick, pickKind, SC_NEEDS, SC_NONE } = await import('../../ui/js/radio.js');
const settings = await import('../../ui/js/views/settings.js');
const { playLink, SC } = await import('../../ui/js/soundcloud.js');

const toastEl = env.el('#toast'), npEl = env.el('#np');
const reset = () => {
 resetRadioState();
 resetProviderState();
 setRoute({ name: 'home' });
 loadLibrary(DEMO);
 S.up = []; S.cur = null; S.playing = false; S.playPending = false; S.repeat = 'off'; S.locked = false;
 S.posMs = 0; S.at = performance.now();
 H.settings = null;
 store.settings.autoplay = false;
 store.likes.clear(); store.recent = []; store.songPlays = {};
 toastEl.hidden = true; toastEl.innerHTML = '';
 delete window.banana.appleMix;
 onBridge({ op: 'appleStatus', payload: { state: 'unavailable' } });
 onBridge({ op: 'addons', payload: { addons: [] } });
 env.take();
};
const connected = () => onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
const setAppleMix = next => {
 window.banana.appleMix = payload => { env.calls.push(['appleMix', payload]); return typeof next === 'function' ? next(payload) : next; };
};
const appleSong = (catalog, title, extra = {}) => {
 const id = appleTrackId({ identity: { catalog }, title, artist: 'The Band', album: 'Album', durationMs: 180000, ...extra });
 song(id).appleArtists = [{ id: 'art1', name: 'The Band' }];
 return id;
};
const entry = (id, track, origin = 'pick') => ({ entry: { id, track, origin }, availability: { state: 'confirmed' } });
const appleEntry = (id, catalog, title = 'Apple ' + catalog, origin = 'pick') => entry(id, { identity: { catalog }, title, artist: 'The Band', album: 'Album', durationMs: 180000 }, origin);
const localTrack = n => ({ identity: { local: localId(n) }, title: 'Song ' + n, artist: 'Artist One', album: 'Album A', durationMs: 180000 });
const localEntry = (id, n, origin = 'pick') => entry(id, localTrack(n), origin);
const snapshot = (extra = {}) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: 1, playing: true, position_ms: 0, shuffle: false, repeat: 'off', can_next: false, has_history: false, current: null, picks: [], lane: [], tail: [], ...extra } });

// ---------- pure local mix ----------

test('local radio puts the seed first, prefers same artist then same genre, uses real likes/plays and penalizes recent plays', () => {
 const albums = new Map([
  ['al.rock', { id: 'al.rock', genre: 'Rock' }], ['al.rock2', { id: 'al.rock2', genre: ' rock ' }], ['al.jazz', { id: 'al.jazz', genre: 'Jazz' }]
 ]);
 const songs = new Map([
  ['seed', { id: 'seed', artistId: 'a', albumId: 'al.rock' }],
  ['same-artist', { id: 'same-artist', artistId: 'a', albumId: 'al.jazz' }],
  ['same-genre', { id: 'same-genre', artistId: 'b', albumId: 'al.rock2' }],
  ['liked', { id: 'liked', artistId: 'c', albumId: 'al.jazz' }],
  ['played', { id: 'played', artistId: 'd', albumId: 'al.jazz' }]
 ]);
 const out = localMix('seed', {
  songs, albums, likes: new Set(['liked']), plays: { played: 12, liked: 0 }, recent: [],
  rng: () => 0.5
 });
 assert.equal(out[0], 'seed');
 assert.ok(out.indexOf('same-artist') < out.indexOf('same-genre'), 'same artist beats same genre');
 assert.ok(out.indexOf('same-genre') < out.indexOf('played'), 'same genre beats unrelated likes and plays');
 assert.ok(out.indexOf('played') < out.indexOf('liked'), 'real plays raise an unrelated song above an unplayed one');
 // A recent play lowers the score inside the same tier.
 const pair = new Map([
  ['seed', { id: 'seed', artistId: 'a', albumId: 'al.rock' }],
  ['fresh', { id: 'fresh', artistId: 'a', albumId: 'al.rock' }], ['recent', { id: 'recent', artistId: 'a', albumId: 'al.rock' }]
 ]);
 const ordered = localMix('seed', { songs: pair, albums, recent: ['recent', 'other'], rng: () => 0.5 });
 assert.ok(ordered.indexOf('fresh') < ordered.indexOf('recent'), 'the recent play is penalized');
});

test('local radio caps each artist and the mix length, skips SoundCloud/Apple, and never invents play counts from a hash', () => {
 const songs = new Map([['seed', { id: 'seed', artistId: 'a', albumId: 'al.rock' }]]);
 for (let i = 0; i < 8; i++) songs.set('same' + i, { id: 'same' + i, artistId: 'a', albumId: 'al.rock' });
 for (let i = 0; i < 40; i++) songs.set('other' + i, { id: 'other' + i, artistId: 'b' + i, albumId: 'al.rock' });
 songs.set('cloud', { id: 'cloud', artistId: 'z', albumId: 'al.rock', sc: { link: 'https://soundcloud.com/a/b' } });
 songs.set('apple', { id: 'apple', artistId: 'z', albumId: 'al.rock', apple: true });
 const albums = new Map([['al.rock', { id: 'al.rock', genre: 'Rock' }]]);
 const out = localMix('seed', { songs, albums, likes: [], plays: {}, recent: [], rng: () => 0.5 });
 assert.equal(out.length, LOCAL_MIX_LIMIT);
 assert.equal(new Set(out).size, out.length);
 assert.equal(out[0], 'seed');
 assert.equal(out.filter(id => id.startsWith('same')).length, LOCAL_MIX_PER_ARTIST - 1, 'the seed counts toward its artist cap');
 assert.equal(out.includes('cloud') || out.includes('apple'), false);
 // A missing plays entry is zero; a high hash value for the id never acts like a play count.
 const noPlays = localMix('seed', { songs, albums, likes: [], plays: {}, recent: [], perArtist: 1, rng: () => 0.5 });
 const zeroPlays = localMix('seed', { songs, albums, likes: [], plays: Object.fromEntries([...songs.keys()].map(id => [id, 0])), recent: [], perArtist: 1, rng: () => 0.5 });
 assert.deepEqual(noPlays, zeroPlays);
 // A one-song library stops cleanly at the seed.
 const tiny = new Map([['seed', songs.get('seed')]]);
 assert.deepEqual(localMix('seed', { songs: tiny, albums, rng: () => 0.5 }), ['seed']);
});

test('local radio uses a first real play as 1, not a hash value', () => {
 reset();
 onBridge({ op: 'library', payload: localLibrary([{ id: 'al.a', size: 3, title: 'Album A' }]) });
 store.likes.clear(); store.recent = []; store.songPlays = {}; env.take();
 const ids = [...Lib.songs.keys()].filter(id => id.startsWith('l.')).sort();
 played(ids[0]);
 assert.equal(store.songPlays[ids[0]], 1);
 const opts = { songs: Lib.songs, albums: Lib.albums, likes: store.likes, recent: store.recent, rng: () => 0.5 };
 assert.deepEqual(localMix(ids[1], { ...opts, plays: store.songPlays }), localMix(ids[1], { ...opts, plays: { [ids[0]]: 1 } }));
 reset();
});

// ---------- menu and contracts ----------

test('Start radio is on local song menus and hidden for SoundCloud; Apple offers Similar artists mix only with catalog and credited artist', () => {
 reset();
 const labels = items => items.filter(x => x !== '-' && !x.heading).map(x => x.label);
 assert.ok(labels(songMenuItems('d101')).includes('Start radio'));
 const sc = { id: 'sc.radio', transient: true, title: 'Cloud', sc: { link: 'https://soundcloud.com/a/b' }, identity: { soundCloud: 'https://soundcloud.com/a/b' } };
 Lib.songs.set(sc.id, sc);
 const scItems = songMenuItems(sc.id);
 assert.equal(scItems.some(x => x.id === 'radio' || x.label === 'Start radio'), false, 'a SoundCloud row keeps Song info, copy and share but never offers Start radio');
 Lib.songs.delete(sc.id);
 const appleId = appleTrackId({ identity: { catalog: '9001' }, title: 'Apple Seed', artist: 'The Band', album: null, durationMs: 180000 });
 assert.equal(labels(songMenuItems(appleId)).includes('Similar artists mix'), false, 'Apple mix needs host-named credits');
 song(appleId).appleArtists = [{ id: 'art1', name: 'The Band' }];
 assert.ok(labels(songMenuItems(appleId)).includes('Similar artists mix'));
 const upload = appleTrackId({ identity: { libraryUpload: 'i.upload' }, title: 'Upload', artist: 'U', album: null, durationMs: 0 });
 song(upload).appleArtists = [{ id: 'art1', name: 'U' }];
 assert.equal(labels(songMenuItems(upload)).includes('Similar artists mix'), false, 'an Apple upload has no catalog seed');
 assert.deepEqual(MIX_FAILURES, ['appleUnavailable', 'appleBusy', 'notFound', 'notListed', 'empty']);
 assert.equal(WIRE.in.mix, 'appleMix'); assert.equal(WIRE.out.mix, 'appleMix'); assert.equal(WIRE.out.mixFailed, 'appleMixFailed');
 assert.deepEqual(cleanMixFailed({ request: 4, code: 'empty' }), { request: 4, code: 'empty' });
 assert.deepEqual(cleanMixFailed({ request: 4, code: 'somethingNew' }), { request: 4, code: 'appleUnavailable' });
 assert.equal(cleanMix({ request: 4, tracks: 'x' }), null);
 assert.equal(DEFAULT_SETTINGS.autoplay, false);
 const html = settings.sectionHtml('playback');
 assert.match(html, /id="lbl-autoplay">Autoplay<\/span>/);
 assert.match(html, /data-set="autoplay" aria-checked="false"/);
});

test('Start radio plays the seed first then scored local songs as one list, with no invented hash plays', () => {
 reset();
 env.take();
 assert.equal(runSongPick('d101', 'radio'), true);
 const sent = env.take();
 assert.deepEqual(sent.map(([op]) => op), ['startList']);
 const calls = eachSong(sent);
 assert.deepEqual(calls[0][1].track.identity, { catalog: 'd101' }, 'the clicked song stays first');
 assert.ok(calls.length > 1 && calls.length <= 25, 'a bounded local mix follows');
 const ids = calls.map(([, p]) => p.track.identity.catalog);
 assert.equal(new Set(ids).size, ids.length, 'no repeats');
});

test('Apple Similar artists mix sends the seed and credited artist, ignores foreign answers, drops queued songs and keeps the seed first', () => {
 reset();
 connected();
 loadLibrary({ ...DEMO, local: true });
 const seed = appleSong('9001', 'Seed');
 appleTrackId({ identity: { catalog: '9101' }, title: 'Current', artist: 'The Band', album: 'Album', durationMs: 180000 });
 snapshot({ current: appleEntry(1, '9101', 'Current') });
 env.take();
 let nextId = 40;
 setAppleMix(() => ++nextId);
 assert.equal(runSongPick(seed, 'radio'), true);
 const sent = env.take();
 assert.deepEqual(sent, [['appleMix', { seed: '9001', artist: 'art1' }]]);
 assert.equal(RADIO.pending.id, 41); assert.equal(RADIO.pending.mode, 'radio');
 // A foreign request id is not this answer.
 onBridge({ op: 'appleMix', payload: { request: 99, tracks: [{ identity: { catalog: '9999' }, title: 'Other', artist: 'X', album: null, durationMs: 1000 }] } });
 assert.equal(RADIO.pending.id, 41);
 assert.deepEqual(env.take(), []);
 const tracks = [
  { identity: { catalog: '9001' }, title: 'Seed', artist: 'The Band', album: null, durationMs: 180000 },
  { identity: { catalog: '9101' }, title: 'Already current', artist: 'The Band', album: null, durationMs: 180000 },
  { identity: { catalog: '9102' }, title: 'New song', artist: 'The Band', album: null, durationMs: 180000 },
  { identity: { catalog: '9001' }, title: 'Seed again', artist: 'The Band', album: null, durationMs: 180000 }
 ];
 onBridge({ op: 'appleMix', payload: { request: 41, tracks } });
 assert.equal(RADIO.pending, null);
 const played = env.take();
 assert.deepEqual(eachSong(played).map(([op, p]) => [op, p.track.identity]), [['startList', { catalog: '9001' }], ['startList', { catalog: '9102' }]], 'seed first, queued current dropped, no duplicate');
 // A clean failure clears the pending request and reports an honest line.
 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 const again = appleSong('9001', 'Seed'); setAppleMix(() => 77); env.take();
 assert.equal(runSongPick(again, 'radio'), true);
 const req = env.take()[0][1];
 assert.deepEqual(req, { seed: '9001', artist: 'art1' });
 onBridge({ op: 'appleMixFailed', payload: { request: 78, code: 'notFound' } });
 assert.equal(RADIO.pending.id, 77, 'a foreign failure is ignored');
 onBridge({ op: 'appleMixFailed', payload: { request: 77, code: 'notFound' } });
 assert.equal(RADIO.pending, null);
 assert.match(toastEl.innerHTML, /no top songs/);
});

// ---------- autoplay and SoundCloud ----------

test('local autoplay fires only when a new last entry starts, appends through appendAutoplay, and marks the new Up next rows as Autoplay', () => {
 reset();
 onBridge({ op: 'library', payload: localLibrary([{ id: 'al.a', size: 4, title: 'Album A' }]) });
 store.recent = []; store.songPlays = {}; store.likes.clear(); store.settings.autoplay = true;
 env.take();
 snapshot({ current: localEntry(701, 1) });
 const appended = env.take();
 assert.equal(appended.length, 3, 'three other local songs were appended');
 assert.ok(appended.every(([op]) => op === 'appendAutoplay'), 'autoplay appends through its own op');
 assert.equal(appended.some(([, p]) => p.track.identity.local === localId(1)), false, 'the current song is not queued again');
 assert.deepEqual(new Set(appended.map(([, p]) => p.track.identity.local)), new Set([localId(2), localId(3), localId(4)]));
 assert.equal(RADIO.pending, null);
 // The host answers with tail entries; they are marked and draw as Banana's autoplay picks, still removable.
 const tail = [2, 3, 4].map((n, i) => localEntry(201 + i, n, 'auto'));
 snapshot({ current: localEntry(701, 1), tail });
 assert.deepEqual(env.take(), [], 'no second batch starts while the same entry keeps playing');
 assert.ok(S.up.every(e => isAutoplayPick(e.key)));
 renderNP();
 assert.equal((npEl.innerHTML.match(/class="uprow autoplay"/g) || []).length, 3);
 assert.equal((npEl.innerHTML.match(/<span class="arname ellipsis">(?:<button class="textlink"[^>]*>[^<]*<\/button>|[^<])*<\/span><svg class="autospark" width="12"/g) || []).length, 3);
 assert.equal((npEl.innerHTML.match(/aria-description="Added by autoplay"/g) || []).length, 3);
 assert.doesNotMatch(npEl.innerHTML, /autotag|title="Added by autoplay"/);
 assert.match(npEl.innerHTML, /data-act="removeQ"/);
});

test('autoplay stays off with Repeat on, and manual Clear or a new MIDI-style pause on the same entry never refills the queue', () => {
 reset();
 onBridge({ op: 'library', payload: localLibrary([{ id: 'al.a', size: 3, title: 'Album A' }]) });
 store.recent = []; store.songPlays = {}; store.likes.clear(); store.settings.autoplay = true;
 env.take();
 // Repeat on: no autoplay batch.
 snapshot({ current: localEntry(711, 1), repeat: 'all' });
 assert.deepEqual(env.take(), []);
 // Queue starts with a pick; clearing it while the same song continues does not trigger autoplay.
 reset(); onBridge({ op: 'library', payload: localLibrary([{ id: 'al.a', size: 3, title: 'Album A' }]) });
 store.recent = []; store.songPlays = {}; store.likes.clear(); store.settings.autoplay = true; env.take();
 snapshot({ current: localEntry(712, 1), picks: [localEntry(713, 2)] });
 assert.deepEqual(env.take(), [], 'no autoplay while another song is still queued');
 A.clear();
 assert.deepEqual(env.take().map(([op]) => op), ['clearQueue']);
 snapshot({ current: localEntry(712, 1), picks: [] });
 assert.deepEqual(env.take(), [], 'Clear empties the queue without autoplay refilling it');
 // Pausing the last entry cancels a pending Apple autoplay, and resuming the same entry does not retrigger it.
 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 const seed2 = appleSong('9501', 'Last Apple 2');
 store.settings.autoplay = true; setAppleMix(() => 91); env.take();
 snapshot({ current: appleEntry(802, '9501') });
 assert.deepEqual(env.take(), [['appleMix', { seed: '9501', artist: 'art1' }]]);
 assert.equal(RADIO.pending.mode, 'autoplay');
 A.toggle();
 assert.deepEqual(env.take().map(([op]) => op), ['togglePlay']);
 onBridge({ op: 'appleMix', payload: { request: 91, tracks: [{ identity: { catalog: '9501' }, title: 'Seed', artist: 'The Band', album: null, durationMs: 1000 }, { identity: { catalog: '9502' }, title: 'Later', artist: 'The Band', album: null, durationMs: 1000 }] } });
 assert.deepEqual(env.take(), [], 'a paused manual stop never lands the late autoplay batch');
 snapshot({ current: appleEntry(802, '9501'), playing: false });
 snapshot({ current: appleEntry(802, '9501'), playing: true });
 assert.deepEqual(env.take(), [], 'resuming the same entry does not start a new autoplay request');
 // Clear while an Apple autoplay request is pending cancels it and the late answer adds nothing.
 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 appleSong('9510', 'Clear Apple'); store.settings.autoplay = true; setAppleMix(() => 92); env.take();
 snapshot({ current: appleEntry(803, '9510') });
 assert.deepEqual(env.take(), [['appleMix', { seed: '9510', artist: 'art1' }]]);
 A.clear();
 env.take();
 onBridge({ op: 'appleMix', payload: { request: 92, tracks: [{ identity: { catalog: '9510' }, title: 'Seed', artist: 'The Band', album: null, durationMs: 1000 }, { identity: { catalog: '9511' }, title: 'Should not land', artist: 'The Band', album: null, durationMs: 1000 }] } });
 assert.deepEqual(env.take(), [], 'Clear cancels the waiting autoplay batch');
 snapshot({ current: appleEntry(803, '9510') });
 assert.deepEqual(env.take(), [], 'Clear does not trigger autoplay for the same entry');
});

test('autoplay goes on when only songs that could not play are left in Up next', () => {
 for (const [can_next, batch] of [[false, 2], [true, 0]]) {
  reset(); onBridge({ op: 'library', payload: localLibrary([{ id: 'al.a', size: 3, title: 'Album A' }]) });
  store.settings.autoplay = true; env.take();
  const failed = { ...localEntry(722, 2), availability: { state: 'unavailable', reason: 'fileMissing' } };
  snapshot({ current: localEntry(721, 1), picks: [failed], can_next });
  assert.equal(env.take().filter(([op]) => op === 'appendAutoplay').length, batch, 'a marked song that still waits for its turn holds autoplay back');
  renderNP();
  assert.match(npEl.innerHTML, /File not found/);
  assert.match(npEl.innerHTML, /data-act="skipU"[^>]*>Skip<\/button><button class="mini" data-act="retryU"/);
 }
});

test('the message for a song that was passed over names it and the short reason', () => {
 reset();
 for (const [reason, words] of [['notInStorefront', 'Wrong region'], ['fileMissing', 'File not found'], ['onlyInCloud', 'Only in the cloud'], ['unknown', 'Unavailable'], ['restricted', 'Blocked by Apple'], ['soundCloudPreview', 'Only a preview']]) {
  onBridge({ op: 'notice', payload: { kind: { kind: 'passedOver', title: 'Low Tide', reason }, undo: null } });
  assert.match(toastEl.innerHTML, new RegExp('Skipped Low Tide: ' + words));
 }
});

test('a batch still on its way for the old song is dropped when the listener plays another, and the marks follow the host', () => {
  reset(); connected(); loadLibrary({ ...DEMO, local: true });
  appleSong('9520', 'Old Apple'); const next = appleSong('9521', 'New Apple'); store.settings.autoplay = true; setAppleMix(() => 93); env.take();
  snapshot({ current: appleEntry(804, '9520') });
  assert.equal(RADIO.pending.mode, 'autoplay');
  env.take();
  // Before the host's next snapshot: the old request is still for the current entry.
  A.playSong(next);
  env.take();
  onBridge({ op: 'appleMix', payload: { request: 93, tracks: [{ identity: { catalog: '9520' }, title: 'Seed', artist: 'The Band', album: null, durationMs: 1000 }, { identity: { catalog: '9522' }, title: 'Old pick', artist: 'The Band', album: null, durationMs: 1000 }] } });
  assert.deepEqual(env.take(), []);
  // A song the host calls Banana's is marked, also after a restart; once the listener has moved it, it is not.
  setAppleMix(() => 94);
  snapshot({ current: appleEntry(805, '9521'), tail: [appleEntry(806, '9522', 'Pick', 'auto')] });
  assert.equal(isAutoplayPick(806), true);
  snapshot({ current: appleEntry(805, '9521'), tail: [appleEntry(806, '9522', 'Pick', 'queued')] });
  assert.equal(isAutoplayPick(806), false);
});

test('the batch after a new start leaves out the picks that start removed, unless there is nothing else', () => {
 reset();
 onBridge({ op: 'library', payload: localLibrary([{ id: 'al.a', size: 6, title: 'Album A' }]) });
 store.recent = []; store.songPlays = {}; store.likes.clear(); store.settings.autoplay = true; env.take();
 const added = () => env.take().filter(([op]) => op === 'appendAutoplay').map(([, p]) => p.track.identity.local).sort();
 const autos = (from, ns) => ns.map((n, i) => localEntry(from + i, n, 'auto'));
 snapshot({ current: localEntry(1201, 1), tail: autos(1210, [2, 3, 4]) });
 env.take();
 snapshot({ current: localEntry(1202, 5) });
 assert.deepEqual(added(), [localId(1), localId(6)]);
 // Every other song was just removed, so those are used rather than leaving Up next empty.
 snapshot({ current: localEntry(1202, 5), tail: autos(1220, [1, 2, 3, 4, 6]) });
 env.take();
 snapshot({ current: localEntry(1203, 5) });
 // Four is the most one artist gets in a mix.
 assert.equal(added().length, 4);

 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 appleSong('9801', 'Old one'); appleSong('9802', 'Old two'); appleSong('9803', 'New start'); store.settings.autoplay = true;
 let rid = 140; setAppleMix(() => ++rid); env.take();
 const mix = catalogs => onBridge({ op: 'appleMix', payload: { request: rid, tracks: catalogs.map(catalog => ({ identity: { catalog }, title: 'Apple ' + catalog, artist: 'The Band', album: null, durationMs: 1000 })) } });
 const appended = () => env.take().filter(([op]) => op === 'appendAutoplay').map(([, p]) => p.track.identity.catalog);
 const old = [appleEntry(1231, '9801', 'Old one', 'auto'), appleEntry(1232, '9802', 'Old two', 'auto')];
 snapshot({ current: localEntry(1230, 1), tail: old });
 env.take();
 snapshot({ current: appleEntry(1233, '9803') });
 env.take();
 mix(['9803', '9801', '9804', '9802']);
 assert.deepEqual(appended(), ['9804']);
 snapshot({ current: appleEntry(1233, '9803'), tail: old });
 env.take();
 snapshot({ current: appleEntry(1234, '9803') });
 env.take();
 mix(['9803', '9801', '9802']);
 assert.deepEqual(appended(), ['9801', '9802']);
});

test('Play on a SoundCloud link drops a mix answer still on its way for the song before it', () => {
 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 appleSong('9900', 'Playing'); store.settings.autoplay = true; setAppleMix(() => 150); env.take();
 snapshot({ current: appleEntry(1301, '9900') });
 assert.equal(RADIO.pending.mode, 'autoplay');
 env.take();
 playLink('https://soundcloud.com/forss/flickermood');
 onBridge({ op: 'appleMix', payload: { request: 150, tracks: [{ identity: { catalog: '9901' }, title: 'Old pick', artist: 'The Band', album: null, durationMs: 1000 }] } });
 assert.deepEqual(env.take().filter(([op]) => op === 'appendAutoplay'), []);
 clearTimeout(SC.timer); SC.state = 'idle';
});

test('Apple autoplay appends after its mix answer only when the queue is still empty, drops the seed, and Clean reset does not leak', () => {
 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 appleSong('9600', 'Seed'); store.settings.autoplay = true; setAppleMix(() => 120); env.take();
 snapshot({ current: appleEntry(901, '9600') });
 assert.deepEqual(env.take(), [['appleMix', { seed: '9600', artist: 'art1' }]]);
 onBridge({ op: 'appleMix', payload: { request: 120, tracks: [
  { identity: { catalog: '9600' }, title: 'Seed', artist: 'The Band', album: null, durationMs: 1000 },
  { identity: { catalog: '9601' }, title: 'One', artist: 'The Band', album: null, durationMs: 1000 },
  { identity: { catalog: '9602' }, title: 'Two', artist: 'The Band', album: null, durationMs: 1000 }
 ] } });
 const appends = env.take();
 assert.deepEqual(appends.map(([op, p]) => [op, p.track.identity]), [['appendAutoplay', { catalog: '9601' }], ['appendAutoplay', { catalog: '9602' }]], 'seed is current so only new songs append');
 // If the queue is not empty when the answer arrives, the batch is dropped.
 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 appleSong('9610', 'Seed2'); store.settings.autoplay = true; setAppleMix(() => 121); env.take();
 // A first snapshot with no current does not trigger; then a snapshot with the last Apple song starts the request.
 snapshot({ current: appleEntry(902, '9610') });
 env.take();
 // Start another last entry after a song was queued before its answer: simulate a new Apple current key with an existing pick.
 appleSong('9611', 'Seed3'); store.settings.autoplay = true; setAppleMix(() => 122); env.take();
 snapshot({ current: appleEntry(903, '9611') });
 env.take();
 snapshot({ current: appleEntry(903, '9611'), picks: [entry(904, { identity: { catalog: 'd101' }, title: 'Local', artist: 'North Hall', album: null, durationMs: 1000 })] });
 onBridge({ op: 'appleMix', payload: { request: 122, tracks: [
  { identity: { catalog: '9611' }, title: 'Seed', artist: 'The Band', album: null, durationMs: 1000 },
  { identity: { catalog: '9612' }, title: 'Too late', artist: 'The Band', album: null, durationMs: 1000 }
 ] } });
 assert.deepEqual(env.take(), [], 'queue-empty guard drops the batch when something is already queued');
});

const scAddon = (state, capabilities = ['search', 'related']) => onBridge({ op: 'addons', payload: { addons: [{ id: 'soundcloud-web', name: 'SoundCloud (unofficial)', version: '0.4.0', source: 'soundcloud', state, capabilities, official: true }] } });
const scLinkAt = n => 'https://soundcloud.com/a/song-' + n;
const scEntry = (id, n, origin = 'pick') => entry(id, { identity: { soundCloud: scLinkAt(n) }, title: 'Cloud ' + n, artist: 'Uploader', durationMs: 1000 }, origin);
const scAnswer = (request, ns) => onBridge({ op: 'providerRelated', payload: { source: 'soundcloud', query_id: request, failed: false, tracks: ns.map(n => ({ identity: { soundCloud: scLinkAt(n) }, title: 'Cloud ' + n, artist: 'Uploader', album: null, durationMs: 1000 })) } });

test('a SoundCloud last item without an add-on that can name related songs says what is missing and asks for nothing', () => {
 for (const [state, capabilities, need] of [['available', [], SC_NEEDS.missing], ['off', [], SC_NEEDS.off], ['on', ['search'], SC_NEEDS.old]]) {
  reset(); store.settings.autoplay = true; scAddon(state, capabilities); env.take();
  snapshot({ current: scEntry(801, 1) });
  assert.deepEqual(env.take().filter(([op]) => op === 'providerRelated' || op === 'appendAutoplay'), []);
  assert.equal(autoplayNotice(), need);
  assert.ok(queueHtml().includes(need));
  assert.doesNotMatch(queueHtml(), /Nothing queued/);
  snapshot({ current: scEntry(801, 1), picks: [scEntry(802, 2)] });
  assert.equal(autoplayNotice(), '', 'a queued song replaces the notice');
 }
});

test('the add-on names related songs: queued and played ones are left out, and an empty answer says so', () => {
 reset(); store.settings.autoplay = true; scAddon('on'); let next = 40;
 window.banana.providerRelated = payload => { env.calls.push(['providerRelated', payload]); return ++next; };
 env.take();
 // The host shows the entry first and says that it plays a moment later.
 snapshot({ current: scEntry(801, 1), playing: false });
 assert.equal(env.take().some(([op]) => op === 'providerRelated'), false);
 snapshot({ current: scEntry(801, 1) });
 const asked = env.take().find(([op]) => op === 'providerRelated');
 assert.deepEqual(asked[1], { source: 'soundcloud', ref: scLinkAt(1) });
 scAnswer(RADIO.pending.id, [1, 2, 3, 2]);
 assert.deepEqual(env.take().map(([op, p]) => [op, p.track.identity.soundCloud, p.related]), [['appendAutoplay', scLinkAt(2), undefined], ['appendAutoplay', scLinkAt(3), undefined]]);
 snapshot({ current: scEntry(803, 3, 'auto') });
 env.take();
 scAnswer(RADIO.pending.id, [1, 3]);
 assert.deepEqual(env.take(), []);
 assert.equal(autoplayNotice(), SC_NONE);
 // After a search pick the rows are tagged Related, found again by their link.
 reset(); scAddon('on'); window.banana.providerRelated = () => 60; env.take();
 RADIO.related = { song: 'sc.none', link: scLinkAt(5), until: performance.now() + 1000 };
 snapshot({ current: scEntry(820, 5) });
 env.take();
 scAnswer(60, [6]);
 assert.deepEqual(env.take().map(([op, p]) => [op, p.track.identity.soundCloud, p.related]), [['appendAutoplay', scLinkAt(6), true]], 'the host is told these are related songs');
 snapshot({ current: scEntry(820, 5), tail: [scEntry(821, 6, 'related')] });
 assert.equal(pickKind(821), 'related');
 delete window.banana.providerRelated;
});

// ---------- item 51: what plays after the song the user picked ----------

const { viewSearch } = await import('../../ui/js/views/search.js');
const { ctxs } = await import('../../ui/js/views/shared.js');
const { PLAY, isBoundedSource } = await import('../../ui/js/host.js');
const libraryOf = size => { onBridge({ op: 'library', payload: localLibrary([{ id: 'al.a', size, title: 'Album A' }]) }); store.recent = []; store.songPlays = {}; store.likes.clear(); env.take(); };
const searchCtx = () => { viewSearch('Song'); return ctxs.get('search'); };

test('a song picked in search plays on its own, then related songs follow, even with Autoplay off', () => {
 reset(); libraryOf(6);
 const ctx = searchCtx();
 assert.equal(ctx.solo, true, 'the search results are a solo context');
 assert.ok(ctx.ids.length > 2, 'there are other results to leave alone');
 const pick = localId(2);
 A.playSong(pick, ctx, ctx.ids.indexOf(pick));
 const sent = env.take();
 assert.deepEqual(sent.map(([op, p]) => [op, p.track.identity.local]), [['playNow', pick]], 'only the picked song is sent: the other results are never queued');
 assert.equal(PLAY.bounded, false);
 assert.equal(store.settings.autoplay, false);
 snapshot({ current: localEntry(1001, 2) });
 const related = env.take();
 assert.ok(related.length >= 1 && related.every(([op]) => op === 'appendAutoplay'), 'related songs are appended after it');
 assert.equal(related.some(([, p]) => p.track.identity.local === pick), false, 'not the picked song again');
 // They are tagged as related, not as Autoplay, because the setting is off.
 snapshot({ current: localEntry(1001, 2), tail: related.map(([, p], i) => entry(1100 + i, p.track, 'related')) });
 assert.deepEqual(env.take(), [], 'no second batch for the same song');
 renderNP();
 // Related songs carry the "Related" chip, not Autoplay's sparkle or tooltip row class.
 const count = re => (npEl.innerHTML.match(re) || []).length;
 assert.equal(count(/<span class="autotag" title="Related to the song you picked in search">Related<\/span>/g), related.length);
 assert.equal(count(/aria-description="Related to the song you picked in search"/g), related.length);
 assert.doesNotMatch(npEl.innerHTML, /autospark|uprow autoplay|Added by autoplay/);
 // The wish is used once: the next song to start does not ask again.
 snapshot({ current: localEntry(1002, 3) });
 assert.deepEqual(env.take(), [], 'with Autoplay off nothing else is added');
});

test('after a restart the host keeps related songs apart from Autoplay ones', () => {
 reset(); libraryOf(6);
 // A first snapshot with both kinds already in Up next, as a restored queue arrives: the page marked nothing itself.
 snapshot({ current: localEntry(1020, 1), tail: [localEntry(1021, 2, 'related'), localEntry(1022, 3, 'auto')] });
 assert.deepEqual(S.up.map(e => pickKind(e.key)), ['related', 'autoplay']);
 // Moving a row by hand makes it the listener's own, and it loses its mark.
 snapshot({ current: localEntry(1020, 1), tail: [localEntry(1021, 2, 'queued'), localEntry(1022, 3, 'auto')] });
 assert.deepEqual(S.up.map(e => pickKind(e.key)), ['', 'autoplay']);
});

test('related songs wait for an empty queue and stop when playback changes', () => {
 reset(); libraryOf(6);
 const ctx = searchCtx();
 A.playSong(localId(2), ctx, 1); env.take();
 snapshot({ current: localEntry(1011, 2), picks: [localEntry(1012, 4)] });
 assert.deepEqual(env.take(), [], 'a queue the user built is left alone');
 assert.equal(RADIO.related, null);
 A.playSong(localId(2), ctx, 1); env.take();
 A.toggle(); env.take();
 assert.equal(RADIO.related, null, 'pausing before the song shows up cancels the wish');
 snapshot({ current: localEntry(1013, 2) });
 assert.deepEqual(env.take(), []);
});

test('an artist, playlist or album plays only its own music: no Autoplay after the last song, while a single song still gets it', () => {
 reset(); libraryOf(6); store.settings.autoplay = true;
 assert.equal(isBoundedSource({ kind: 'artist' }) && isBoundedSource({ kind: 'appleArtist' }) && isBoundedSource({ kind: 'playlist' }) && isBoundedSource({ kind: 'album' }), true);
 assert.equal(isBoundedSource({ kind: 'apple', bounded: true }), true);
 assert.equal(isBoundedSource({ kind: 'apple' }) || isBoundedSource({ kind: 'library' }) || isBoundedSource({ kind: 'liked' }) || isBoundedSource(null), false);
 const ids = [1, 2, 3].map(localId);
 for (const src of [{ kind: 'artist', id: 'nobody', title: 'Band' }, { kind: 'playlist', id: 'nope', title: 'List' }, { kind: 'album', id: 'nope', title: 'Disc' }, { kind: 'apple', id: 'k', title: 'Apple list', bounded: true }]) {
  A.playList(ids, 0, src); env.take();
  assert.equal(PLAY.bounded, true, src.kind);
  snapshot({ current: localEntry(1021, 3) });
  assert.deepEqual(env.take(), [], src.kind + ': the last song of its own music starts and nothing is added');
  assert.equal(autoplayNotice(), '');
  S.cur = null; resetRadioState();
 }
 // A source that is not bounded, and a single song, still get Autoplay when the setting is on.
 A.playList(ids, 0, { kind: 'apple', id: 'k', title: 'Apple songs' }); env.take();
 assert.equal(PLAY.bounded, false);
 snapshot({ current: localEntry(1022, 3) });
 assert.ok(env.take().some(([op]) => op === 'appendAutoplay'), 'an unbounded list is followed by Autoplay');
 S.cur = null; resetRadioState();
 A.playList(ids, 0, { kind: 'artist', id: 'nobody', title: 'Band' }); env.take();
 A.playSong(localId(4)); env.take();
 assert.equal(PLAY.bounded, false, 'picking one song afterwards ends the bounded play');
 snapshot({ current: localEntry(1023, 4) });
 assert.ok(env.take().some(([op]) => op === 'appendAutoplay'));
});

test('an Apple search pick asks for related songs from the credited artist, queues them after it and is silent when Apple cannot answer', () => {
 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 const id = appleSong('9701', 'Picked');
 const other = appleSong('9702', 'Other result');
 setAppleMix(() => 130); env.take();
 const ctx = { key: 'search', ids: [other, id], src: null, solo: true };
 A.playSong(id, ctx, 1);
 assert.deepEqual(env.take().map(([op, p]) => [op, p.track.identity]), [['playNow', { catalog: '9701' }]], 'the other result is not queued');
 snapshot({ current: appleEntry(1031, '9701') });
 assert.deepEqual(env.take(), [['appleMix', { seed: '9701', artist: 'art1' }]]);
 assert.equal(RADIO.pending.mode, 'related');
 onBridge({ op: 'appleMix', payload: { request: 130, tracks: [
  { identity: { catalog: '9701' }, title: 'Picked', artist: 'The Band', album: null, durationMs: 1000 },
  { identity: { catalog: '9703' }, title: 'Similar one', artist: 'The Band', album: null, durationMs: 1000 },
  { identity: { catalog: '9704' }, title: 'Similar two', artist: 'The Band', album: null, durationMs: 1000 }
 ] } });
 assert.deepEqual(env.take().map(([op, p]) => [op, p.track.identity]), [['appendAutoplay', { catalog: '9703' }], ['appendAutoplay', { catalog: '9704' }]], 'the picked song is not repeated');
 // A failed answer says nothing: the user did not ask for the mix.
 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 const again = appleSong('9711', 'Picked again'); setAppleMix(() => 131); env.take();
 A.playSong(again, { key: 'search', ids: [again], src: null, solo: true }); env.take();
 snapshot({ current: appleEntry(1032, '9711') }); env.take();
 onBridge({ op: 'appleMixFailed', payload: { request: 131, code: 'notFound' } });
 assert.equal(RADIO.pending, null);
 assert.equal(toastEl.hidden, true, 'no toast for related songs that could not be found');
});

test('an Apple artist played from search is that artist only: no Autoplay after it, and a mix radio cancels a waiting related request', async () => {
 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 const { requestAppleArtist, AA } = await import('../../ui/js/appleArtist.js');
 const { route } = await import('../../ui/js/router.js');
 let rid = 600;
 window.banana.appleArtist = payload => { env.calls.push(['appleArtist', payload]); return ++rid; };
 store.settings.autoplay = true; env.take();
 requestAppleArtist('5765');
 const entry = AA.cache.get('5765');
 entry.playFromSearch = route;
 onBridge({ op: 'appleArtistPage', payload: { request: rid, artist: '5765', name: 'The Band', songs: [
  { identity: { catalog: '8001' }, libraryId: null, title: 'One', artist: 'The Band', album: null, durationMs: 1000 },
  { identity: { catalog: '8002' }, libraryId: null, title: 'Two', artist: 'The Band', album: null, durationMs: 1000 }], albums: [] } });
 assert.ok(env.take().some(([op]) => op === 'startList'), 'the artist starts playing');
 assert.equal(PLAY.bounded, true, 'an artist from search is bounded music');
 snapshot({ current: appleEntry(1051, '8002') });
 assert.deepEqual(env.take().filter(([op]) => op === 'appleMix' || op === 'addToEnd' || op === 'appendAutoplay'), [], 'nothing is added after the artist even with Autoplay on');
 // The search results code passes the same source for an artist whose page is already loaded.
 const source = readFileSync(new URL('../../ui/js/views/search.js', import.meta.url), 'utf8');
 assert.match(source, /A\.playList\(artist\.songs,0,\{kind:'appleArtist'/);
 // Start radio while a related request is waiting replaces it instead of saying Apple is busy.
 reset(); connected(); loadLibrary({ ...DEMO, local: true });
 const picked = appleSong('9801', 'Picked'), seed = appleSong('9802', 'Radio seed');
 let nextMix = 200; setAppleMix(() => ++nextMix); env.take();
 A.playSong(picked, { key: 'search', ids: [picked], src: null, solo: true }); env.take();
 snapshot({ current: appleEntry(1061, '9801') }); env.take();
 assert.equal(RADIO.pending.mode, 'related');
 assert.equal(runSongPick(seed, 'radio'), true);
 assert.equal(RADIO.pending.mode, 'radio');
 assert.equal(toastEl.hidden, true, 'no busy line');
});

test('a play that is not a search pick clears the wish for related songs', () => {
 reset(); libraryOf(5);
 const ctx = searchCtx();
 A.playSong(localId(2), ctx, 1); env.take();
 assert.ok(RADIO.related);
 A.playList([localId(3), localId(4)], 0, null); env.take();
 assert.equal(RADIO.related, null);
 A.playSong(localId(2), ctx, 1); env.take();
 assert.ok(RADIO.related);
 A.playSong(localId(5)); env.take();
 assert.equal(RADIO.related, null);
});

test('a SoundCloud link picked in search plays on its own and nothing is invented for it', () => {
 reset(); env.take();
 const link = 'https://soundcloud.com/a/b';
 const sc = { id: 'sc.pick', transient: true, title: 'Cloud', sc: { link }, identity: { soundCloud: link } };
 Lib.songs.set(sc.id, sc);
 A.playSong(sc.id, { key: 'search', ids: [sc.id, 'd101'], src: null, solo: true });
 const sent = env.take();
 assert.equal(sent.some(([op, p]) => op === 'playNext' || op === 'startList' || op === 'addToEnd' || op === 'appendAutoplay' || (p && p.track && p.track.identity && p.track.identity.local === 'd101')), false, 'the other result is not queued');
 assert.equal(RADIO.related.link, link, 'related songs are wished for by the link the pick plays by');
 snapshot({ current: entry(1041, { identity: { soundCloud: link }, title: 'Cloud', artist: 'Uploader', durationMs: 0 }) });
 assert.equal(env.take().some(([op]) => op === 'addToEnd' || op === 'appendAutoplay' || op === 'appleMix' || op === 'providerRelated'), false);
 assert.equal(RADIO.related, null, 'the wish is used once');
 assert.equal(toastEl.hidden, true, 'no unavailable line when Autoplay is off');
 Lib.songs.delete(sc.id);
});

test('local radio skips unplayable songs and a seed that cannot play', () => {
 const songs = new Map([
  ['seed', { id: 'seed', artistId: 'a', albumId: 'al' }],
  ['good', { id: 'good', artistId: 'a', albumId: 'al' }],
  ['opus', { id: 'opus', artistId: 'a', albumId: 'al', unplayable: 'opusSurround' }],
 ]);
 const albums = new Map([['al', { id: 'al', genre: 'Rock' }]]);
 assert.deepEqual(localMix('seed', { songs, albums, rng: () => 0.5 }), ['seed', 'good']);
 assert.deepEqual(localMix('opus', { songs, albums, rng: () => 0.5 }), []);
 assert.deepEqual(localMix('seed', { songs, albums, includeSeed: false, rng: () => 0.5 }), ['good']);
});
// ---------- Don't recommend ----------

const { SIMILAR_KEEP, isBlocked, similarToBlocked, blockEntry, readBlocks, addBlockEntry } = await import('../../ui/js/logic/blocks.js');
const { blockList, untilWords, unblock } = await import('../../ui/js/dontRecommend.js');
const { queueMenuItems, queueMenuTarget, runQueuePick } = await import('../../ui/js/rowMenus.js');
const DAY = 86400000;
const unblockAll = () => { store.blocked = []; store.settings.blockFor = '1w'; };

test('a blocked song or artist is known by its ids and names until its time is over', () => {
 const song1 = { id: 'x1', apple: true, identity: { catalog: '111' }, title: 'One', artistName: 'Ana', appleArtists: [{ id: 'art9', name: 'Ana' }] };
 const entry = blockEntry('song', song1, {}, '1w', 1000);
 assert.equal(entry.until, 1000 + 7 * DAY);
 const same = { id: 'l.' + '0'.repeat(31) + '1', title: ' one ', artistName: 'ANA' };
 assert.equal(isBlocked([entry], same, {}, 2000), true, 'the same song from another source');
 assert.equal(isBlocked([entry], { ...same, title: 'Two' }, {}, 2000), false);
 assert.equal(isBlocked([entry], same, {}, 1000 + 7 * DAY), false, 'over after a week');

 const artist = blockEntry('artist', song1, {}, 'forever', 1000);
 assert.equal(artist.until, 0);
 for (const s of [
  { title: 'Other', artistName: 'Ana' },
  { title: 'Other', artistName: 'Ben feat. Ana' },
  { title: 'Other', artistName: 'Ben (ft. Cy & Ana)' },
  { title: 'Other', artistName: 'Renamed', appleArtists: [{ id: 'art9', name: 'Renamed' }] }
 ]) assert.equal(isBlocked([artist], s, {}, 1e15), true, s.artistName);
 assert.equal(isBlocked([artist], { title: 'Other', artistName: 'Anabel' }, {}, 2000), false);
 assert.equal(isBlocked([artist], { title: 'Other', performer: 'Dee', artistName: 'Dee' }, { albumArtist: 'Various Artists' }, 2000), false);

 // A song on this PC is also known by its file, so it stays blocked after its tags change.
 const file = { id: 'l.' + 'a'.repeat(32), title: 'Track 01', artistName: 'Unknown Artist' };
 const local = blockEntry('song', file, {}, '1w', 1000);
 assert.deepEqual(local.keys, ['l:' + file.id, 't:unknown artist|track 01']);
 assert.equal(isBlocked([local], { ...file, title: 'Renamed' }, {}, 2000), true, 'retagged');
 assert.deepEqual(readBlocks(JSON.parse(JSON.stringify([entry, artist, { kind: 'x' }, null, { ...entry, keys: [] }]))), [entry, artist]);
 assert.deepEqual(addBlockEntry([entry, artist], { ...artist, until: 5 }, 1000 + 8 * DAY).map(e => e.id), [artist.id], 'entries that ran out go');
});

test('local radio and local autoplay leave blocked songs and artists out, and the seed the listener asked for stays', () => {
 reset(); unblockAll();
 assert.equal(runSongPick('d101', 'radio'), true);
 const all = eachSong(env.take()).map(([, p]) => p.track.identity.catalog);
 const other = all[1];
 assert.equal(runSongPick(other, 'blockSong'), true);
 assert.match(toastEl.innerHTML, /won&#39;t pick|won't pick/);
 env.take();
 runSongPick('d101', 'radio');
 const after = eachSong(env.take()).map(([, p]) => p.track.identity.catalog);
 assert.equal(after[0], 'd101');
 assert.equal(after.includes(other), false);
 assert.ok(songMenuItems(other).find(x => x.id === 'block').sub.items.some(x => x.label === 'Recommend this song again'));

 runSongPick('d101', 'blockArtist');
 env.take();
 runSongPick('d101', 'radio');
 const seedArtist = song('d101').artistId;
 const rest = eachSong(env.take()).map(([, p]) => p.track.identity.catalog);
 assert.equal(rest[0], 'd101', 'what the listener starts always plays');
 assert.equal(rest.slice(1).some(id => song(id).artistId === seedArtist), false);
 unblockAll();
});

test('with fewer similar songs on, one in four by the same artist or genre is still picked', () => {
 const songs = new Map([['seed', { id: 'seed', artistId: 'a', albumId: 'al' }]]);
 for (let i = 0; i < 8; i++) songs.set('r' + i, { id: 'r' + i, artistId: 'r' + i, albumId: 'al', performer: 'Rock ' + i });
 songs.set('jazz', { id: 'jazz', artistId: 'j', performer: 'Jay', genre: 'Jazz' });
 const albums = new Map([['al', { id: 'al', genre: 'Rock' }]]);
 const genre = s => albums.get(s.albumId)?.genre || s.genre;
 const entry = blockEntry('song', { title: 'Gone', artistName: 'Ana' }, { genre: 'Rock' }, 'forever', 1000);
 assert.equal(entry.genre, 'rock');
 assert.deepEqual(readBlocks([entry]), [entry]);
 assert.equal(similarToBlocked([entry], { title: 'B', artistName: 'Ana' }, {}, 2000), true);
 assert.equal(similarToBlocked([entry], { title: 'B', artistName: 'Ben' }, {}, 2000), false);
 let n = 0;
 const thinned = s => similarToBlocked([entry], s, { genre: genre(s) }, 2000) && n++ % SIMILAR_KEEP !== 0;
 const ids = localMix('seed', { songs, albums, thinned, includeSeed: false, rng: () => 0.5 });
 assert.equal(ids.filter(id => id !== 'jazz').length, 2);
 assert.ok(ids.includes('jazz'));
 assert.match(settings.sectionHtml('playback'), /data-set="blockSimilar" aria-checked="false"/);
});

test('the Apple mix leaves a blocked artist out, and Settings lists the choice with Undo', () => {
 reset(); unblockAll();
 connected();
 loadLibrary({ ...DEMO, local: true });
 const seed = appleSong('9001', 'Seed');
 const unwanted = appleSong('9300', 'Unwanted');
 song(unwanted).artistName = 'Nope';
 song(unwanted).appleArtists = [{ id: 'art2', name: 'Nope' }];
 store.settings.blockFor = 'forever';
 assert.equal(runSongPick(unwanted, 'blockArtist'), true);
 setAppleMix(() => 71);
 env.take();
 runSongPick(seed, 'radio');
 env.take();
 const track = (catalog, title, artist) => ({ identity: { catalog }, title, artist, album: 'Album', durationMs: 1000, libraryId: null });
 onBridge({ op: 'appleMix', payload: { request: 71, tracks: [track('9001', 'Seed', 'The Band'), track('9301', 'Also unwanted', 'Nope'), track('9302', 'Wanted', 'The Band')] } });
 assert.deepEqual(eachSong(env.take()).map(([, p]) => p.track.identity.catalog), ['9001', '9302']);

 const html = settings.sectionHtml('playback');
 assert.match(html, /data-set="blockFor"/);
 assert.match(html, /Nope<\/span><\/span><span class="ksm">Artist .* until you undo it/);
 assert.match(html, /data-act="unblock" data-index="0"[^>]* aria-label="Recommend again"/);
 assert.equal(blockList().length, 1);
 assert.equal(unblock(blockList()[0].id), true);
 assert.equal(blockList().length, 0);
 assert.equal(untilWords({ until: Date.UTC(2027, 0, 5, 12) }, new Date(Date.UTC(2026, 11, 29, 12))), 'until Jan 5, 2027');
 unblockAll();
});

test('blocking a waiting Autoplay pick from Up next takes it out and leaves the listener\'s own rows', () => {
 reset(); unblockAll();
 loadLibrary({ ...DEMO, local: true });
 const lane = [localEntry(2, 2), localEntry(3, 3)];
 snapshot({ current: localEntry(1, 1), picks: [], lane: [], tail: lane });
 RADIO.marks.add(2);
 env.take();
 const row = S.up.find(e => e.key === 2);
 // What a right-click on the row hands to the menu, which names the song differently from the queue's own entry.
 const el = { dataset: { key: '2', song: row.song }, closest: sel => sel === '.uprow' ? el : null, querySelector: () => el };
 const target = queueMenuTarget(el);
 assert.ok(queueMenuItems(target).find(x => x.id === 'block').sub.items.some(x => x.id === 'blockArtist'));
 assert.equal(runQueuePick(target, 'blockArtist'), true);
 const sent = env.take().filter(([op]) => op === 'remove' || op === 'removeMany');
 assert.deepEqual(sent, [['remove', { entry: 2 }]]);
 // The host's notice for the removal stays quiet, and the toast's Undo takes back both the block and the removal.
 onBridge({ op: 'notice', payload: { kind: { kind: 'removed', title: 'x' }, undo: 41 } });
 assert.match(toastEl.innerHTML, /pick songs by Artist One/);
 toastEl._undo();
 assert.equal(store.blocked.length, 0);
 assert.deepEqual(env.take().filter(([op]) => op === 'undo'), [['undo', { scope: { kind: 'notice', token: 41 } }]]);
 unblockAll();
});
