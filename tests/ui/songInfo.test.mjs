// Song info, credits, copy and share: pure metadata rules, dialog markup, menu wiring, clipboard and system share fallbacks,
// and Now Playing controls. All host data is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, localId, localLibrary } from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1600; globalThis.innerHeight = 1000;
const handlers = new Map();
const realAdd = document.addEventListener, realQuery = document.querySelector;
document.addEventListener = (type, fn) => { if (!handlers.has(type)) handlers.set(type, []); handlers.get(type).push(fn); };
document.querySelector = selector => selector === '.side' ? null : realQuery(selector);
const savedGlobals = { ResizeObserver: globalThis.ResizeObserver, addEventListener: globalThis.addEventListener,
  setInterval: globalThis.setInterval, setTimeout: globalThis.setTimeout };
Object.assign(globalThis, { ResizeObserver: class { observe() {} }, addEventListener() {}, setInterval() {}, setTimeout() {} });
try { await import('../../ui/js/main.js'); }
finally { document.addEventListener = realAdd; document.querySelector = realQuery; Object.assign(globalThis, savedGlobals); }

const { A, onBridge, quiet } = await import('../../ui/js/host.js');
const { Lib, S, song, store, loadLibrary, flushSave } = await import('../../ui/js/state.js');
const { DEMO } = await import('../../ui/js/demo.js');
const { appleTrackId } = await import('../../ui/js/apple.js');
const { songMenuItems, runSongPick } = await import('../../ui/js/actions.js');
const { openContextMenuFor } = await import('../../ui/js/rowMenus.js');
const { resetProviderState } = await import('../../ui/js/providers.js');
const { setRoute } = await import('../../ui/js/router.js');
const { renderNP } = await import('../../ui/js/player/nowplaying.js');
const info = await import('../../ui/js/songInfo.js');

const menu = env.el('#menu'), toastEl = env.el('#toast'), dialog = env.el('#songInfo');
const fire = (type, ev) => {
 let prevented = false;
 const e = { preventDefault() { prevented = true; }, shiftKey: false, altKey: false, ctrlKey: false, metaKey: false, isTrusted: true, ...ev };
 for (const fn of handlers.get(type) || []) fn(e);
 return { prevented, e };
};
const button = (dataset, attrs = {}) => {
 const b = { dataset, disabled: false, closest: sel => sel === '[data-act]' && 'act' in dataset ? b : null,
  getAttribute: name => Object.prototype.hasOwnProperty.call(attrs, name) ? attrs[name] : (name === 'aria-expanded' ? 'false' : null),
  setAttribute() {}, removeAttribute() {},
  getBoundingClientRect: () => ({ left: 1260, top: 20, right: 1320, bottom: 48, width: 60, height: 28 }) };
 return b;
};
const reset = () => {
 quiet(0, 'added', ''); resetProviderState(); setRoute({ name: 'home' }); loadLibrary(DEMO);
 S.up = []; S.cur = null; S.playing = false; S.locked = false; menu.hidden = true; toastEl.hidden = true;
 const status = env.el('#songInfoStatus'); status.innerHTML = ''; status.hidden = true; env.take();
};
const localSong = () => { onBridge({ op: 'library', payload: localLibrary([{ id: 'al.info', size: 2, title: 'Info Album' }]) }); return localId(1); };
const withNavigator = async (value, fn) => {
 const before = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
 Object.defineProperty(globalThis, 'navigator', { value, configurable: true, writable: true });
 try { return await fn(); } finally { if (before) Object.defineProperty(globalThis, 'navigator', before); else delete globalThis.navigator; }
};
const snapshot = (playing = true, id = 500) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: 1, playing, position_ms: 0, shuffle: false, repeat: 'off', can_next: false, has_history: false,
 current: { entry: { id, track: { identity: { local: localId(1) }, title: 'Local Song', artist: 'Artist One', album: 'Info Album', durationMs: 180000 }, origin: 'pick' }, availability: { state: 'confirmed' } }, picks: [], lane: [] } });

test('local song info shows known metadata, optional credits and file fields, and only links that exist', () => {
 reset();
 const id = localSong();
 let m = info.songInfo(id);
 assert.equal(m.title, 'Song 1'); assert.equal(m.artists, 'Artist One'); assert.equal(m.album, 'Info Album'); assert.equal(m.year, '2020');
 assert.equal(m.duration, '3:00'); assert.equal(m.source, 'Local file'); assert.equal(m.link, null); assert.equal(m.copy.path, ''); assert.equal(m.copy.link, '');
 assert.match(m.copy.info, /Title: Song 1\nArtist: Artist One\nAlbum: Info Album\nYear: 2020\nDuration: 3:00\nSource: Local file/);
 assert.equal(m.copy.title, 'Song 1'); assert.equal(m.copy.artistTitle, 'Artist One - Song 1');
 assert.equal(info.providerLink(song(id)), null, 'a local song never gains a provider link');
 Object.assign(song(id), { format: 'FLAC', bitrateKbps: 1000, sampleRateHz: 48000, filePath: 'C:\\Music\\Song 1.flac', label: 'Test Label', writers: ['Writer A', 'Writer B'], producers: 'Producer P', composers: ['Composer C'] });
 m = info.songInfo(id);
 assert.equal(m.format, 'FLAC'); assert.equal(m.bitrate, '1000 kbps'); assert.equal(m.sampleRate, '48000 Hz'); assert.equal(m.filePath, 'C:\\Music\\Song 1.flac');
 assert.equal(m.label, 'Test Label'); assert.equal(m.writers, 'Writer A, Writer B'); assert.equal(m.producers, 'Producer P'); assert.equal(m.composers, 'Composer C');
 assert.equal(m.copy.path, 'C:\\Music\\Song 1.flac'); assert.match(m.copy.info, /Label: Test Label\nWriters: Writer A, Writer B\nProducers: Producer P\nComposers: Composer C\nFormat: FLAC\nBitrate: 1000 kbps\nSample rate: 48000 Hz$/);
 assert.doesNotMatch(m.copy.info, /File:|C:\\Music\\Song 1\.flac/, 'shared song info leaves out the local file path');
 assert.equal(runSongPick(id, 'info'), true);
 assert.equal(dialog.open, true);
 for (const text of ['Song 1', 'Artist One', 'Info Album', '2020', '3:00', 'FLAC', '1000 kbps', '48000 Hz', 'C:\\Music\\Song 1.flac', 'Test Label', 'Writer A, Writer B', 'Producer P', 'Composer C', 'Copy file path']) assert.ok(dialog.innerHTML.includes(text), text);
 assert.doesNotMatch(dialog.innerHTML, /Copy .* link/, 'a local song offers no provider link button');
 assert.doesNotMatch(dialog.innerHTML, /<a class="textlink"/);
 fire('click', { target: button({ act: 'closeInfo' }) });
 assert.equal(dialog.open, false);
});

test('a plain local song marks missing file details Not provided instead of inventing format, bitrate or path', () => {
 reset();
 const id = localSong();
 assert.equal(runSongPick(id, 'info'), true);
 assert.match(dialog.innerHTML, /<h3>File<\/h3><dl class="infoRows" aria-label="File details"><div class="infoRow"><dt>Format<\/dt><dd><span class="notprovided">Not provided<\/span><\/dd><\/div>/);
 assert.equal(songMenuItems(id).some(x => x.id === 'copyPath'), false, 'no dead Copy file path menu item when no path exists');
 fire('click', { target: button({ act: 'closeInfo' }) });
});

test('Apple song info lists credited artists, marks missing credits Not provided, and never invents a storefront link', () => {
 reset();
 for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
 const id = appleTrackId({ identity: { catalog: '7011' }, title: 'Search Hit', artist: 'Singer & Guest', album: 'Record', durationMs: 180000 });
 const s = song(id);
 s.appleArtists = [{ id: 'a1', name: 'Singer' }, { id: 'a2', name: 'Guest' }, { id: 'a3', name: null }];
 const m = info.songInfo(id);
 assert.equal(m.artists, 'Singer, Guest', 'named Apple credits replace the combined line');
 assert.equal(m.album, 'Record'); assert.equal(m.year, ''); assert.equal(m.duration, '3:00'); assert.equal(m.source, 'Apple Music');
 assert.equal(m.label, ''); assert.equal(m.writers, ''); assert.equal(m.producers, ''); assert.equal(m.composers, ''); assert.equal(m.link, null);
 assert.equal(info.providerLink(s), null, 'no storefront on the row means no Apple Music link');
 assert.equal(info.providerLink({ ...s, apple: true, identity: { catalog: '7011' }, appleStorefront: 'usa' }), null, 'a malformed storefront is refused');
 assert.deepEqual(info.providerLink({ ...s, apple: true, identity: { catalog: '7011' }, appleStorefront: 'US' }), { service: 'Apple Music', url: 'https://music.apple.com/us/song/7011' });
 const labels = songMenuItems(id).map(x => x && x.label || '');
 for (const wanted of ['Song info and credits', 'Copy song info', 'Copy title', 'Copy artist and title', 'Share']) assert.ok(labels.includes(wanted), wanted);
 assert.equal(labels.some(l => l.startsWith('Copy ') && l.endsWith(' link')), false, 'no Apple link item without a storefront');
 assert.equal(info.openSongInfo(id), true);
 assert.match(dialog.innerHTML, /<div class="infoRow"><dt>Artists<\/dt><dd><button class="textlink" data-act="go" data-route="appleArtist" data-id="a1">Singer<\/button>, <button class="textlink" data-act="go" data-route="appleArtist" data-id="a2">Guest<\/button><\/dd><\/div>/);
 assert.match(dialog.innerHTML, /<div class="infoRow"><dt>Year<\/dt><dd><span class="notprovided">Not provided<\/span><\/dd><\/div>/);
 assert.match(dialog.innerHTML, /<h3>Credits<\/h3><dl class="infoRows" aria-label="Credits"><div class="infoRow"><dt>Label<\/dt><dd><span class="notprovided">Not provided<\/span><\/dd><\/div>/);
 assert.match(dialog.innerHTML, /<div class="infoRow"><dt>Link<\/dt><dd><span class="notprovided">Not provided<\/span><\/dd><\/div>/);
 assert.doesNotMatch(dialog.innerHTML, /href="https?:\/\//, 'no invented Apple URL appears in markup');
 info.closeSongInfo();
});

test('SoundCloud items expose their real canonical link in menus, the dialog and copy actions', async () => {
 reset();
 const link = 'https://soundcloud.com/artist/cloud-song';
 const item = { id: 'sc.1', title: 'Cloud Song', artistName: 'Uploader', albumName: '', durationMs: 0, transient: true, identity: { soundCloud: link }, sc: { link } };
 Lib.songs.set(item.id, item);
 const m = info.songInfo(item.id, item);
 assert.equal(m.source, 'SoundCloud'); assert.equal(m.artists, 'Uploader'); assert.equal(m.year, ''); assert.equal(m.duration, ''); assert.equal(m.link.url, link);
 assert.match(m.copy.info, /Source: SoundCloud\nLink: https:\/\/soundcloud\.com\/artist\/cloud-song$/);
 assert.deepEqual(songMenuItems(item.id).filter(x => x !== '-').map(x => x.label), ['Play now', 'Play next', 'Add to queue', 'Like song', 'Don\'t recommend this song', 'Don\'t recommend this artist', 'Song info and credits', 'Copy title', 'Copy artist and title', 'Share', 'Open on SoundCloud']);
 const row = { dataset: { song: item.id }, classList: { contains: () => false }, closest: sel => sel === '[data-song]' ? row : null };
 assert.equal(openContextMenuFor(row, { x: 20, y: 20 }), true, 'SoundCloud rows can open the info/copy/share menu');
 assert.doesNotMatch(menu.innerHTML, /data-mi="copyLink"/, 'Share is the one way to copy a song link');
 let copied = null;
 await withNavigator({ clipboard: { writeText: async text => { copied = text; } } }, async () => {
  assert.equal(await info.shareSong(item.id), true);
  assert.equal(copied, link);
  assert.match(toastEl.innerHTML, /Link copied/);
 });
 assert.equal(info.openSongInfo(item.id), true);
 assert.ok(dialog.innerHTML.includes('href="' + link + '"') || dialog.innerHTML.includes('href="' + link.replace(/&/g, '&amp;') + '"'));
 assert.ok(!dialog.innerHTML.includes('Copy SoundCloud link'));
 info.closeSongInfo();
 Lib.songs.delete(item.id);
});

test('Copy actions report success and failure through the clipboard, and Share copies a link or says there is none', async () => {
 reset();
 const id = localSong();
 Object.assign(song(id), { format: 'FLAC', filePath: 'C:\\Music\\Song 1.flac' });
 let copied = null;
 await withNavigator({ clipboard: { writeText: async text => { copied = text; } } }, async () => {
  assert.equal(await info.copySongField(id, 'copyInfo'), true);
  assert.equal(copied, info.songInfo(id).copy.info);
  assert.doesNotMatch(copied, /File:|C:\\Music\\Song 1\.flac/, 'Copy song info omits the local file path');
  assert.match(toastEl.innerHTML, /Copied song info/);
  assert.equal(await info.copySongField(id, 'copyTitle'), true); assert.equal(copied, 'Song 1'); assert.match(toastEl.innerHTML, /Copied title/);
  assert.equal(await info.copySongField(id, 'copyArtistTitle'), true); assert.equal(copied, 'Artist One - Song 1'); assert.match(toastEl.innerHTML, /Copied artist and title/);
  assert.equal(await info.copySongField(id, 'copyPath'), true); assert.equal(copied, 'C:\\Music\\Song 1.flac'); assert.match(toastEl.innerHTML, /Copied file path/);
 });
 await withNavigator({ clipboard: { writeText: async () => { throw new Error('denied'); } } }, async () => {
  assert.equal(await info.copySongField(id, 'copyTitle'), false);
  assert.ok(toastEl.innerHTML.includes('Couldn&#39;t copy to clipboard.'));
 });
 // While Song info is open, confirmations show in the dialog instead of the page toast behind its backdrop.
 assert.equal(info.openSongInfo(id), true);
 toastEl.hidden = true; env.el('#songInfoStatus').hidden = true; env.el('#songInfoStatus').innerHTML = '';
 await withNavigator({ clipboard: { writeText: async text => { copied = text; } } }, async () => {
  assert.equal(await info.copySongField(id, 'copyTitle'), true);
  assert.equal(copied, 'Song 1');
  assert.equal(env.el('#songInfoStatus').hidden, false);
  assert.match(env.el('#songInfoStatus').innerHTML, /Copied title/);
  assert.equal(toastEl.hidden, true, 'the page toast stays hidden while the dialog shows the confirmation');
 });
 info.closeSongInfo();
 // Menu copy action through main.js click wiring reaches the clipboard with the dialog closed (page toast).
 copied = null;
 await withNavigator({ clipboard: { writeText: async text => { copied = text; } } }, async () => {
  fire('click', { target: button({ act: 'copyArtistTitle', id }) });
  await new Promise(r => setTimeout(r, 0));
  assert.equal(copied, 'Artist One - Song 1');
  assert.match(toastEl.innerHTML, /Copied artist and title/);
 });
 // A song on this PC has no link: Share copies title and artist and says so. The system share sheet is never opened.
 copied = null;
 await withNavigator({ share: async () => { throw new Error('must not share'); }, clipboard: { writeText: async text => { copied = text; } } }, async () => {
  assert.equal(await info.shareSong(id), true);
  assert.equal(copied, 'Song 1 by Artist One');
  assert.match(toastEl.innerHTML, /No link for this song\. Copied title and artist\./);
 });
 await withNavigator({}, async () => {
  assert.equal(await info.copySongField(id, 'copyTitle'), false, 'no clipboard and no execCommand fails calmly');
  assert.ok(toastEl.innerHTML.includes('Couldn&#39;t copy to clipboard.'));
 });
});

test('Now Playing shows the lyrics toggle where song info was, beside the hide button', () => {
 reset();
 onBridge({ op: 'snapshot', payload: { state: 'open', rev: 1, playing: false, position_ms: 0, picks: [], lane: [] } });
 const np = env.el('#np').innerHTML;
 assert.match(np, /^<div class="nphead"><h2>Now playing<\/h2><span class="nphbtns">/);
 assert.match(np, /<button class="iconbtn" data-act="hideNP" aria-label="Hide Now playing panel">[^]*?<\/button><\/span><\/div>/);
 assert.match(np, /data-act="openFS"[^]*?<\/button><button class="iconbtn" data-act="lyrics" aria-pressed="false" aria-label="Show lyrics" title="Show lyrics">[^]*?<\/button><button class="iconbtn" data-act="hideNP"/);
 assert.doesNotMatch(np, /data-act="songInfo"/, 'song info stays in the song menu and full screen');
});

test('the full-screen view carries Song info through its hooks: real credits and an info button', async () => {
 reset();
 const fsMod = await import('../../ui/js/player/fullscreen.js');
 const extras = await import('../../ui/js/player/nowPlayingExtras.js');
 // Nothing plays: the info button is greyed.
 let tools = fsMod.toolsHtml();
 assert.match(tools, /<button class="iconbtn" data-act="fsAction" data-id="songInfo" aria-label="Song info and credits" title="Song info and credits" disabled>/);
 const id = localSong(); snapshot(true, 600);
 tools = fsMod.toolsHtml();
 assert.doesNotMatch(tools, /data-id="songInfo"[^>]* disabled/);
 // The Credits card is the real one: song info's rows, with fields the host did not send left out, and a way to the full dialog.
 const card = fsMod.slotsHtml(song(id));
 assert.match(card, /<section class="fs-slot" data-slot="credits"><h3>Credits<\/h3><dl class="fs-dl">/);
 for (const needle of ['<dt>Artist</dt>', '<dt>Album</dt>', '<dt>Length</dt>', '<dt>From</dt><dd>Local file</dd>']) assert.ok(card.includes(needle), needle);
 for (const absent of ['Label', 'Writers', 'Producers', 'Composers', 'Not provided']) assert.ok(!card.includes(absent), absent + ' is not drawn when not provided');
 assert.ok(card.includes('data-act="songInfo" data-id="' + id + '"'));
 const withCredits = { ...song(id), label: 'Synthetic Records', writers: ['A Writer', 'B Writer'] };
 const rich = extras.realCreditsHtml(withCredits);
 assert.ok(rich.includes('<dt>Label</dt><dd>Synthetic Records</dd>') && rich.includes('<dt>Writers</dt><dd>A Writer, B Writer</dd>'));
 // The info button opens the dialog for the current song, the same one the panel opens.
 assert.equal(fsMod.runNowPlayingAction('songInfo', button({ act: 'fsAction', id: 'songInfo' })), true);
 assert.equal(dialog.open, true); assert.ok(dialog.innerHTML.includes('Song 1'));
 fire('click', { target: button({ act: 'closeInfo' }) });
 // A hook that is not registered is a no-op, and one that throws never reaches the player.
 assert.equal(fsMod.runNowPlayingAction('nope'), false);
 fsMod.registerNowPlayingAction({ id: 'boom', run() { throw new Error('x'); } });
 assert.equal(fsMod.runNowPlayingAction('boom'), true);
 fsMod.unregisterNowPlayingAction('boom');
});

test('a modal dialog owns Esc over the full-screen view, and the keys that act on the page behind do nothing while it is open', async () => {
 reset();
 const fsMod = await import('../../ui/js/player/fullscreen.js');
 snapshot(true, 700); localSong();
 const realQuery = document.querySelector;
 document.querySelector = s => s === 'dialog[open]' ? (dialog.open ? dialog : null) : realQuery(s);
 const plain = { tagName: 'DIV', id: '', dataset: {}, isContentEditable: false, closest: () => null, matches: () => false, getBoundingClientRect: () => ({ left: 0, bottom: 0 }) };
 try {
  assert.equal(fsMod.openFullscreen(), true);
  // Song info over the view: Esc is left to the dialog, and the view stays.
  fsMod.runNowPlayingAction('songInfo');
  assert.equal(dialog.open, true);
  let r = fire('keydown', { key: 'Escape', target: plain });
  assert.equal(r.prevented, false, 'the dialog\'s own close-on-Esc is not cancelled');
  assert.equal(fsMod.fsOpen(), true, 'the view behind the dialog stays open');
  dialog.close();
  // The dialog is gone: Esc leaves the view.
  r = fire('keydown', { key: 'Escape', target: plain });
  assert.equal(r.prevented, true);
  assert.equal(fsMod.fsOpen(), false);
  // While the view is open, search, find, back and forward, the panel and the queue chord act on a page nobody can see.
  fsMod.openFullscreen();
  const q = env.el('#q'); let focused = 0; const realFocus = q.focus; q.focus = () => { focused++; };
  try {
   for (const ev of [{ key: '/' }, { key: 'k', ctrlKey: true }, { key: 'f', ctrlKey: true }, { key: 'ArrowLeft', altKey: true }, { key: 'ArrowRight', altKey: true }, { key: 'Q', altKey: true, shiftKey: true }, { key: 'R', altKey: true, shiftKey: true }]) {
    r = fire('keydown', { ...ev, target: plain });
    assert.equal(r.prevented, true, JSON.stringify(ev) + ' is swallowed');
   }
   assert.equal(focused, 0, 'the search box behind the view took no focus');
  } finally { q.focus = realFocus; }
  fsMod.closeFullscreen();
  // With the view closed they work again.
  r = fire('keydown', { key: '/', target: plain });
  assert.equal(r.prevented, true);
 } finally { document.querySelector = realQuery; if (fsMod.fsOpen()) fsMod.closeFullscreen(); }
});

test('an Apple song takes the account\'s store country for its link', () => {
 const s = { id: 'a1', apple: true, identity: { catalog: '7011' } };
 info.setAppleStorefront('br');
 assert.deepEqual(info.providerLink(s), { service: 'Apple Music', url: 'https://music.apple.com/br/song/7011' });
 info.setAppleStorefront(undefined);
 assert.equal(info.providerLink(s), null);
});
