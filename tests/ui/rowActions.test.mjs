// Context menus for song and playlist rows, and the heart on song search rows including Apple Music's Banana-owned
// local like path. All host and Apple data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv, onMac } from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const { onBridge, A } = await import('../../ui/js/host.js');
const { Lib, S, song, store, loadLibrary, isLikedSong, metaOf, save, flushSave, KEY } = await import('../../ui/js/state.js');
const { DEMO } = await import('../../ui/js/demo.js');
loadLibrary(DEMO);
const { appleTrackId } = await import('../../ui/js/apple.js');
const { songMenuItems, runSongPick, openSongContextMenu, toggleLike } = await import('../../ui/js/actions.js');
const { localPlaylistMenuItems, localPlaylistTarget, openLocalPlaylistContextMenu, openContextMenuFor, runLocalPlaylistPick, isNativeContextTarget, queueMenuItems, openQueueContextMenu, runQueuePick } = await import('../../ui/js/rowMenus.js');
const { renderPlaylists } = await import('../../ui/js/views/sidebar.js');
const { localLikedIds } = await import('../../ui/js/views/library.js');
const { heartBtn, trackTable, overflowBtn, songCard } = await import('../../ui/js/views/shared.js');
const { resultsHtml } = await import('../../ui/js/views/search.js');
const { AB, appleContextTarget, openApplePlaylistContextMenu, openAppleAlbumContextMenu, browseAct, reg: appleReg } = await import('../../ui/js/appleBrowse.js');
const { renderNP, upRowHtml } = await import('../../ui/js/player/nowplaying.js');
const { resetProviderState } = await import('../../ui/js/providers.js');
const router = await import('../../ui/js/router.js');
const { setRoute } = router;
const { closeMenu, openMenu, menuReturn } = await import('../../ui/js/ui/menu.js');
const { esc } = await import('../../ui/js/ui/dom.js');

const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const menu = env.el('#menu');
const labelsOf = items => items.filter(x => x !== '-' && !x.heading).map(x => x.label);
const assertMenuIcons = (html, label) => {
 const buttons = [...html.matchAll(/<button role="menuitem[^"]*"[^>]*data-mi="([^"]+)"[^>]*>([\s\S]*?)<\/button>/g)];
 assert.ok(buttons.length > 0, label + ': menu has items');
 for (const [, mi, body] of buttons) assert.match(body, /^<span class="mi-ic"><svg [^>]*>[\s\S]*?<\/svg><\/span><span class="mi-t">/, label + ': ' + mi + ' has an icon');
 return buttons.map(m => m[1]);
};

/* The page wiring in main.js: capture its document and window listeners once, with the browser globals it expects to start. */
const handlers = new Map(), onWindow = [];
const realAdd = document.addEventListener, realQuery = document.querySelector;
document.addEventListener = (type, fn) => { if (!handlers.has(type)) handlers.set(type, []); handlers.get(type).push(fn); };
document.querySelector = selector => selector === '.side' ? null : realQuery(selector);
const savedGlobals = { ResizeObserver: globalThis.ResizeObserver, addEventListener: globalThis.addEventListener,
  setInterval: globalThis.setInterval, setTimeout: globalThis.setTimeout };
Object.assign(globalThis, { ResizeObserver: class { observe() {} }, addEventListener: (type, fn, capture) => onWindow.push({ type, fn, capture }), setInterval() {}, setTimeout() {} });
try { await import('../../ui/js/main.js'); }
finally { document.addEventListener = realAdd; document.querySelector = realQuery; Object.assign(globalThis, savedGlobals); }
const fire = (type, ev) => {
 let prevented = false, stopped = false, heard = 0;
 const e = { preventDefault() { prevented = true; }, stopImmediatePropagation() { stopped = true; }, shiftKey: false, altKey: false, ctrlKey: false, metaKey: false, isTrusted: true, ...ev };
 // A capture listener on the window comes before every other one in the page.
 for (const l of onWindow) if (l.type === type && l.capture === true && !stopped) l.fn(e);
 for (const fn of handlers.get(type) || []) if (!stopped) { heard += 1; fn(e); }
 return { prevented, heard, e };
};
const fakeRow = (id, extra = {}) => {
 const row = {
  dataset: { song: id, ...(extra.dataset || {}) }, classList: { contains: c => c === 'off' && !!extra.off }, focused: 0,
  matches: sel => sel === '.tt tbody tr', closest(sel) { return sel === '[data-song]' ? row : null; },
  getBoundingClientRect: () => extra.rect || { left: 100, top: 200, right: 500, bottom: 240, width: 400, height: 40 },
  focus() { this.focused += 1; }, ...extra
 };
 return row;
};
const resetDemo = () => { resetProviderState(); setRoute({ name: 'home' }); loadLibrary(DEMO); menu.hidden = true; };

test('a local song context menu lists working actions and each pick runs', () => {
 resetDemo();
 const id = 'd101';
 store.likes.delete(id);
 const labels = labelsOf(songMenuItems(id, { playable: true }));
 for (const wanted of ['Play next', 'Add to queue', 'Like song', 'Add to playlist', 'Start radio', 'Go to album', 'Go to artist', 'Don\'t recommend', 'Song info', 'Share']) assert.ok(labels.includes(wanted), wanted);
 assert.equal(labels.length, 10, 'and nothing else');
 assert.equal(songMenuItems(id).some((x, i, all) => x === '-' && (i === 0 || i === all.length - 1 || all[i + 1] === '-')), false, 'no stray separators');
 env.take();
 runSongPick(id, 'next');
 assert.deepEqual(env.take().map(([op, p]) => [op, p.track.identity]), [['playNext', metaOf(id).identity]]);
 env.take();
 runSongPick(id, 'queue');
 assert.deepEqual(env.take().map(([op, p]) => [op, p.track.identity]), [['addToEnd', metaOf(id).identity]], 'Add to queue appends at the end instead of using Play next');
 runSongPick(id, 'like');
 assert.equal(store.likes.has(id), true);
 assert.equal(songMenuItems(id).find(x => x.id === 'like').label, 'Unlike song');
 runSongPick(id, 'like');
 assert.equal(store.likes.has(id), false);
 setRoute({ name: 'home' }); runSongPick(id, 'album');
 assert.deepEqual(router.route, { name: 'album', id: 'al.shoreline' });
 setRoute({ name: 'home' }); runSongPick(id, 'artist');
 assert.deepEqual(router.route, { name: 'artist', id: 'ar.north-hall' });
});

test('song menu omits options that cannot work and keeps Apple local likes honest', () => {
 resetDemo();
 for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
 const id = appleTrackId({ identity: { catalog: '7001' }, title: 'Search Hit', artist: 'Singer', album: 'Record', durationMs: 180000 });
 assert.equal(song(id).apple, true);
 let labels = labelsOf(songMenuItems(id));
 for (const wanted of ['Play next', 'Add to queue', 'Like song']) assert.ok(labels.includes(wanted), wanted);
 assert.equal(labels.includes('Go to album'), false, 'a search result has no album page');
 assert.equal(labels.includes('Go to artist'), false, 'without host artist ids there is no artist page');
 assert.equal(labels.some(l => l.startsWith('Add to ') && l !== 'Add to queue'), false, 'a transient Apple song is never added to a local playlist');
 assert.deepEqual(labelsOf(songMenuItems(id, { playable: false })), ['Like song', 'Don\'t recommend', 'Song info', 'Share'], 'an unavailable row keeps what does not play');
 const upload = appleTrackId({ identity: { libraryUpload: 'i.upload' }, title: 'Upload', artist: 'U', album: null, durationMs: 0 });
 assert.equal(labelsOf(songMenuItems(upload)).includes('Like song'), false, 'an upload without a catalog id has no stable like');
 const sc = { id: 'sc.menu', transient: true, sc: { link: 'https://soundcloud.com/a/b' } };
 Lib.songs.set(sc.id, sc);
 assert.deepEqual(labelsOf(songMenuItems(sc.id)), ['Play next', 'Add to queue', 'Like song', 'Don\'t recommend', 'Song info', 'Share'], 'a SoundCloud item queues through the host link path and is liked on this PC, with no playlist or radio');
 assert.deepEqual(labelsOf(songMenuItems(sc.id, { playable: false })), ['Like song', 'Don\'t recommend', 'Song info', 'Share'], 'an unavailable SoundCloud row keeps only what works');
 const playlist = { id: 'sc.set', transient: true, sc: { link: 'https://soundcloud.com/a/sets/b' } };
 Lib.songs.set(playlist.id, playlist);
 assert.equal(labelsOf(songMenuItems(playlist.id)).includes('Like song'), false, 'a playlist is not a song');
 Lib.songs.delete(playlist.id);
 Lib.songs.delete(sc.id);
});

test('Apple search hearts use Banana-owned local likes, update duplicate rows and never trigger row play', () => {
 resetDemo();
 for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
 const id = appleTrackId({ identity: { catalog: '8001' }, title: 'Local Like Hit', artist: 'Artist 8', album: 'Album 8', durationMs: 200000 });
 const s = song(id);
 s.apple = true;
 const off = heartBtn(id);
 assert.ok(off.includes('data-like-key="apple:8001"'));
 assert.ok(off.includes('aria-pressed="false"'));
 assert.ok(off.includes('aria-label="Like Local Like Hit in Banana"'));
 assert.equal(isLikedSong(id), false);
 // The click updates every heart for that catalog and adds the pop class; the CSS fills it and stops motion when reduced.
 const hearts = Array.from({ length: 2 }, () => {
  const cls = new Set();
  return {
   attrs: {}, cls, setAttribute(k, v) { this.attrs[k] = v; }, classList: { add: c => cls.add(c), remove: c => cls.delete(c) }
  };
 });
 const realQ = document.querySelectorAll;
 const selectors = [];
 document.querySelectorAll = sel => { selectors.push(sel); return sel === '.heart[data-like-key="apple:8001"]' ? hearts : []; };
 try {
  env.take();
  const heartButton = { dataset: { act: 'like', id }, disabled: false, closest(sel) { return sel === '[data-act]' ? heartButton : null; } };
  fire('click', { target: heartButton });
  // A second click on an actual row heart is never a row double click either.
  const row = fakeRow(id);
  const inRow = { closest(sel) { return sel === 'button' ? inRow : sel === '.tt tbody tr' ? row : null; } };
  fire('dblclick', { target: inRow });
  assert.deepEqual(env.take().filter(([op]) => op === 'playNow' || op === 'playNext' || op === 'startList'), [], 'heart clicks never play or open rows');
 } finally { document.querySelectorAll = realQ; }
 assert.ok(selectors.some(x => x.includes('.heart[data-like-key="apple:8001"]')));
 assert.equal(hearts[0].attrs['aria-pressed'], 'true');
 assert.equal(hearts[1].attrs['aria-pressed'], 'true');
 assert.equal(hearts[0].attrs['aria-label'], 'Unlike Local Like Hit in Banana');
 assert.equal(hearts[1].attrs['aria-label'], 'Unlike Local Like Hit in Banana');
 assert.ok(hearts[0].cls.has('pop') && hearts[1].cls.has('pop'), 'duplicate rows both animate');
 assert.equal(store.appleLikes['8001'].title, 'Local Like Hit');
 assert.ok(localLikedIds().includes(id), 'the liked Apple search song appears in Liked songs on this PC');
 assert.ok(heartBtn(id).includes('aria-pressed="true"'));
 assert.ok(heartBtn(id).includes('aria-label="Unlike Local Like Hit in Banana"'));
 save(); flushSave();
 const raw = JSON.parse(localStorage.getItem(KEY));
 assert.equal(raw.appleLikes['8001'].title, 'Local Like Hit', 'Banana keeps its own local Apple like');
 assert.equal('ref' in raw.appleLikes['8001'], false);
 // The CSS gives the outline heart, filled accent, hover lift, click pop and reduced-motion fallback.
 const css = read('ui/styles/tracks.css');
 assert.match(css, /\.heart\{position:relative;display:grid;place-items:center;width:32px;height:32px;border-radius:50%;color:var\(--text2\);transition:color var\(--t-fast\),transform var\(--t-fast\) var\(--ease\)\}/);
 assert.match(css, /\.heart svg\{width:17px;height:17px;fill:none;transition:fill var\(--t-fast\) var\(--ease\),transform var\(--t-fast\) var\(--ease\)\}/);
 assert.match(css, /\.heart:hover,\.heart\.hv\{color:var\(--text\);transform:scale\(1\.06\)\}/);
 // The one shared heart animation, the play bar handoff's: pop .42s (1 > .7 > 1.25 > 1) and a six-dot burst after .08s.
 assert.match(css, /\.heart\.pop svg\{animation:pbPop \.42s cubic-bezier\(\.3,\.7,\.2,1\)\}/);
 assert.match(css, /@keyframes pbPop\{0%\{transform:scale\(1\)\}35%\{transform:scale\(\.7\)\}70%\{transform:scale\(1\.25\)\}100%\{transform:scale\(1\)\}\}/);
 assert.match(css, /\.heart\.burst \.hburst i\{animation:pbBurst \.5s \.08s ease-out both\}/);
 assert.match(css, /@keyframes pbBurst\{0%\{opacity:1;transform:translate\(0,0\) scale\(1\)\}100%\{opacity:0;transform:translate\(var\(--dx\),var\(--dy\)\) scale\(\.3\)\}\}/);
 assert.match(css, /\.heart\[aria-pressed="true"\] svg\{fill:currentColor\}/);
 const motion = read('ui/styles/motion.css');
 assert.match(motion, /\.reduce-motion \.heart:hover,\.reduce-motion \.heart\.pop svg,\.reduce-motion \.heart\.burst \.hburst i\{transform:none;animation:none!important\}/);
 assert.match(motion, /@media \(prefers-reduced-motion:reduce\)\{[\s\S]*\*,\*::before,\*::after\{animation:none!important;transition:none!important\}/);
 // Unlike removes the Banana local like too.
 toggleLike(id);
 assert.equal(store.appleLikes['8001'], undefined);
 assert.equal(localLikedIds().includes(id), false);
 assert.ok(heartBtn(id).includes('aria-pressed="false"'));
});

test('local playlist context menus offer only working actions', () => {
 resetDemo();
 assert.deepEqual(labelsOf(localPlaylistMenuItems('pl.golden-hour')), ['Play', 'Add to queue']);
 assert.deepEqual(labelsOf(localPlaylistMenuItems('pl.golden-hour', { page: true })), ['Play next', 'Add to queue']);
 Lib.playlists.set('pl.empty.ctx', { id: 'pl.empty.ctx', title: 'Empty', cover: ['orb', '#111111', '#222222', '#333333'], songIds: [] });
 assert.deepEqual(localPlaylistMenuItems('pl.empty.ctx'), [], 'no dead items on an empty playlist');
 setRoute({ name: 'home' }); S.shuffle = false;
 env.take();
 runLocalPlaylistPick('pl.golden-hour', 'play');
 let calls = env.take();
 assert.equal(calls[0][0], 'startCollection');
 assert.deepEqual(calls[0][1].source, { kind: 'playlist', id: 'pl.golden-hour', title: 'Golden Hour' });
 env.take();
 runLocalPlaylistPick('pl.golden-hour', 'next');
 calls = env.take();
 assert.ok(calls.length > 0 && calls.every(c => c[0] === 'playNext'));
 runLocalPlaylistPick('pl.night-drive', 'queue');
 calls = env.take();
 assert.ok(calls.length > 0 && calls.every(c => c[0] === 'addToEnd'), 'Add to queue appends the playlist songs to the end of the queue');
 Lib.playlists.delete('pl.empty.ctx');
});

test('context menu opens at the pointer with roles and viewport clamping; text fields keep the native menu', () => {
 resetDemo();
 menu.offsetWidth = 208; menu.offsetHeight = 180;
 const row = fakeRow('d101');
 let res = fire('contextmenu', { target: row, clientX: 100, clientY: 200 });
 assert.equal(res.prevented, true);
 assert.equal(menu.hidden, false);
 assert.equal(menu.style.left, '100px');
 assert.equal(menu.style.top, '200px');
 assert.match(menu.innerHTML, /<button role="menuitem" tabindex="-1" data-mi="next"><span class="mi-ic"><svg [^>]*>[\s\S]*?<\/svg><\/span><span class="mi-t">Play next<\/span><\/button>/);
 assert.match(menu.innerHTML, /<button role="menuitem" tabindex="-1" data-mi="like">/);
 assert.equal(assertMenuIcons(menu.innerHTML, 'local song').length, labelsOf(songMenuItems('d101', { playable: true })).length);
 // A right-click near the bottom right corner flips/clamps the menu inside the viewport.
 fire('contextmenu', { target: row, clientX: 1350, clientY: 880 });
 assert.ok(parseFloat(menu.style.left) + 208 <= 1366 - 8 + 1e-6, 'inside the right edge');
 assert.ok(parseFloat(menu.style.top) + 180 <= 900 - 8 + 1e-6, 'inside the bottom edge');
 // Text fields and search inputs keep native behaviour and close a custom menu.
 const input = { tagName: 'INPUT', isContentEditable: false, closest: sel => sel.includes('input') ? input : null };
 assert.equal(isNativeContextTarget(input), true);
 res = fire('contextmenu', { target: input, clientX: 50, clientY: 60 });
 assert.equal(res.prevented, false);
 assert.equal(menu.hidden, true);
 const title = { isContentEditable: true, closest: () => null };
 assert.equal(isNativeContextTarget(title), true);
 res = fire('contextmenu', { target: title, clientX: 10, clientY: 10 });
 assert.equal(res.prevented, false);
 assert.equal(menu.hidden, true);
 // An empty area closes any custom menu and opens none: the native one offers Reload on a Mac.
 fire('contextmenu', { target: row, clientX: 100, clientY: 200 });
 assert.equal(menu.hidden, false);
 const blank = { closest: () => null };
 res = fire('contextmenu', { target: blank, clientX: 10, clientY: 10 });
 assert.equal(res.prevented, true);
 assert.equal(menu.hidden, true);
 // So do a slider, a color and a list: nobody types text there. Every kind of text field keeps copy and paste.
 for (const [types, prevented] of [[['range', 'color', 'select-one'], true], [['search', 'text', 'textarea', 'password'], false]]) {
  for (const type of types) {
   fire('contextmenu', { target: row, clientX: 100, clientY: 200 });
   assert.equal(menu.hidden, false);
   res = fire('contextmenu', { target: { ...input, type }, clientX: 50, clientY: 60 });
   assert.equal(res.prevented, prevented, type);
   assert.equal(menu.hidden, true, type);
  }
 }
});

test('on a Mac a press with Control leaves a native slider and a list alone; on Windows it still acts', () => {
 const stopped = (type, how) => fire('mousedown', { target: { type, closest: () => null }, ...how }).prevented;
 onMac(() => {
  for (const type of ['range', 'select-one']) {
   assert.equal(stopped(type, { ctrlKey: true }), true, type);
   assert.equal(stopped(type, {}), false, type + ' without the key');
  }
  assert.equal(stopped('text', { ctrlKey: true }), false, 'a text field keeps its press');
 });
 for (const type of ['range', 'select-one']) assert.equal(stopped(type, { ctrlKey: true }), false, type);
 fire('mousedown', { target: { closest: () => null } });
});

test('on a Mac a click with Control is the right button and only the menu acts; on Windows it stays a click', () => {
 resetDemo();
 menu.offsetWidth = 208; menu.offsetHeight = 180;
 const row = fakeRow('d101');
 // What is under the pointer: a button that opens a playlist, and an item of the menu.
 const button = { dataset: { act: 'go', route: 'playlist', id: 'pl.golden-hour' }, closest: sel => sel === '[data-act]' ? button : null };
 const item = { dataset: { mi: 'next' }, closest: sel => sel === '#menu' || sel === '#menu [data-mi]' ? item : null };
 // WebKit sends the contextmenu event when the button goes down, and the click when it comes up.
 const press = target => { fire('contextmenu', { target, clientX: 100, clientY: 200, ctrlKey: true }); return !menu.hidden; };
 const opened = how => { fire('pointerdown', { target: button, ...how }); fire('click', { target: button, detail: 1, ...how }); return menu.hidden && router.route.name === 'playlist'; };
 onMac(() => {
  assert.equal(press(row), true);
  const res = fire('click', { target: button, ctrlKey: true, detail: 1 });
  assert.deepEqual([res.prevented, res.heard], [true, 0], 'nothing in the page hears the release');
  assert.equal(menu.hidden, false, 'the menu stays open');
  assert.deepEqual(router.route, { name: 'home' });
  // So does the second of two quick clicks, one with Shift too, and one whose key is let go before the button.
  for (const how of [{ ctrlKey: true, detail: 2 }, { ctrlKey: true, shiftKey: true }, {}]) {
   fire('pointerdown', { target: button, shiftKey: !!how.shiftKey, ctrlKey: true });
   fire('pointerup', { target: button, ...how });
   assert.equal(fire('click', { target: button, detail: 1, ...how }).heard, 0, JSON.stringify(how));
  }
  assert.equal(press({ ...row, dataset: {}, closest: () => null }), false, 'with the menu open, a press elsewhere is heard');
  press(row);
  // Whoever still holds Control can choose from the menu.
  env.take();
  assert.equal(press(item), true, 'the menu waits for the click');
  assert.equal(fire('contextmenu', { target: item, ctrlKey: true }).prevented, true, 'and the native one stays away');
  for (const how of [{ ctrlKey: true, detail: 2 }, { detail: 2 }, { ctrlKey: true, detail: 3 }]) assert.equal(fire('click', { target: item, ...how }).heard, 0, 'a quick second click is no choice: ' + JSON.stringify(how));
  assert.equal(menu.hidden, false);
  fire('click', { target: item, ctrlKey: true, detail: 1 });
  assert.equal(menu.hidden, true);
  assert.deepEqual(env.take().map(([op, p]) => [op, p.track.identity]), [['playNext', metaOf('d101').identity]]);
  // A plain click, one with Command and one from the keyboard, which has no detail, are clicks as before.
  for (const how of [{}, { metaKey: true }, { ctrlKey: true, detail: 0 }]) {
   setRoute({ name: 'home' }); press(row);
   assert.equal(opened(how), true, JSON.stringify(how));
  }
  // A press with Control whose release never reached the page does not eat the next click: that press has only a mousedown.
  setRoute({ name: 'home' }); press(row);
  fire('pointerdown', { target: button, ctrlKey: true }); fire('mousedown', { target: button });
  assert.ok(fire('click', { target: button, detail: 1 }).heard > 0);
 });
 setRoute({ name: 'home' }); press(row);
 assert.equal(press(item), false, 'on Windows a press on the menu closes it');
 press(row);
 assert.equal(opened({ ctrlKey: true }), true);
 resetDemo();
});

test('on a Mac Control+Return opens the menu of what has focus and plays nothing; on Windows Ctrl+Enter still plays', () => {
 resetDemo();
 menu.offsetWidth = 208; menu.offsetHeight = 180;
 const row = fakeRow('d101'), other = fakeRow('d102'), realActive = Object.getOwnPropertyDescriptor(document, 'activeElement');
 const realContains = document.body.contains;
 // macOS sends a contextmenu event at the corner of the row, where round corners leave the table under the point. With its own
 // shortcut turned off, the page gets the key.
 const event = () => fire('contextmenu', { target: { closest: () => null }, clientX: 100, clientY: 239 });
 const key = (extra = {}) => fire('keydown', { target: document.activeElement, key: 'Enter', ctrlKey: true, ...extra });
 const item = { dataset: { mi: 'play' }, closest: s => s.startsWith('#menu') ? item : null, click() { fire('click', { target: item }); }, getBoundingClientRect: () => ({ left: 130, bottom: 280 }) };
 try {
  document.body.contains = () => true;
  document.activeElement = row;
  env.take();
  event();
  assert.equal(menu.hidden, true);
  key();
  assert.deepEqual([menu.hidden, env.take().length], [true, 1]);
  onMac(() => {
   for (const press of [event, key]) {
    document.activeElement = row;
    assert.equal(press().prevented, true);
    assert.deepEqual([menu.hidden, menu.style.left, menu.style.top], [false, '124px', '240px'], 'the same place as Shift+F10');
    // The key held down, or pressed again, neither closes the menu nor picks from it.
    document.activeElement = item;
    fire('contextmenu', { target: menu, clientX: 130, clientY: 279 });
    key();
    assert.deepEqual([menu.hidden, env.take()], [false, []]);
    const before = row.focused;
    fire('keydown', { target: item, key: 'Escape' });
    assert.deepEqual([menu.hidden, row.focused], [true, before + 1], 'Escape goes back to the row');
   }
   document.activeElement = row;
   // The right button is still about the row under the pointer, and Return alone still plays.
   fire('contextmenu', { target: other, clientX: 300, clientY: 239 });
   fire('keydown', { target: other, key: 'Escape' });
   assert.equal(other.focused, 1);
   // A row scrolled out of the window still gets a menu that can be seen: 900 is the height of the window.
   document.activeElement = fakeRow('d101', { rect: { left: 100, bottom: 2000 } });
   key();
   assert.equal(menu.style.top, 900 - 180 + 'px');
   closeMenu();
   document.activeElement = row;
   key({ ctrlKey: false });
   assert.deepEqual([menu.hidden, env.take().length], [true, 1]);
  });
 } finally {
  document.body.contains = realContains;
  if (realActive) Object.defineProperty(document, 'activeElement', realActive); else document.activeElement = null;
  resetDemo();
 }
});

test('context menu keyboard navigation selects with Enter, closes with Esc, and Shift+F10 opens at the row', () => {
 resetDemo();
 menu.offsetWidth = 208; menu.offsetHeight = 180;
 const row = fakeRow('d101');
 const realQ = document.querySelectorAll;
 const realContains = document.body.contains;
 const realActive = Object.getOwnPropertyDescriptor(document, 'activeElement');
 const items = [];
 let res = fire('keydown', { target: row, key: 'ContextMenu' });
 assert.equal(res.prevented, true);
 assert.equal(menu.hidden, false);
 assert.equal(menu.style.left, '124px');
 assert.equal(menu.style.top, '240px');
 assert.equal(typeof menu._onPick, 'function');
 // Keyboard movement uses the real menu item elements.
 const makeItem = mi => {
  const item = {
   dataset: { mi }, focused: 0, closest(sel) { return sel === '#menu [data-mi]' ? item : null; }, focus() { this.focused += 1; document.activeElement = item; },
   click() { fire('click', { target: item }); }
  };
  return item;
 };
 items.push(makeItem('next'), makeItem('like'));
 document.querySelectorAll = sel => sel === '#menu [data-mi]' ? items : [];
 try {
  document.activeElement = items[0];
  fire('keydown', { target: row, key: 'ArrowDown' });
  assert.equal(document.activeElement, items[1]);
  fire('keydown', { target: row, key: 'ArrowDown' });
  assert.equal(document.activeElement, items[0], 'wraps around');
  fire('keydown', { target: row, key: 'ArrowUp' });
  assert.equal(document.activeElement, items[1], 'wraps backwards');
  fire('keydown', { target: row, key: 'Home' });
  assert.equal(document.activeElement, items[0]);
  fire('keydown', { target: row, key: 'End' });
  assert.equal(document.activeElement, items[1]);
  document.activeElement = items[0];
  env.take();
  fire('keydown', { target: row, key: 'Enter' });
  assert.deepEqual(env.take().map(([op, p]) => [op, p.track.identity]), [['playNext', metaOf('d101').identity]], 'Enter selects the focused item');
  assert.equal(menu.hidden, true);
  // Escape closes and returns focus to the row it was opened on.
  document.body.contains = () => true;
  fire('keydown', { target: row, key: 'ContextMenu' });
  assert.equal(menu.hidden, false);
  const before = row.focused;
  fire('keydown', { target: row, key: 'Escape' });
  assert.equal(menu.hidden, true);
  assert.equal(row.focused, before + 1, 'Escape returns focus to the row');
  // A click outside closes without running an action.
  document.body.contains = () => false;
  fire('keydown', { target: row, key: 'ContextMenu' });
  assert.equal(menu.hidden, false);
  fire('click', { target: { closest: () => null } });
  assert.equal(menu.hidden, true);
  // Shift+F10 opens the same menu.
  const res2 = fire('keydown', { target: row, key: 'F10', shiftKey: true });
  assert.equal(res2.prevented, true);
  assert.equal(menu.hidden, false);
  closeMenu();
 } finally {
  document.querySelectorAll = realQ;
  document.body.contains = realContains;
  if (realActive) Object.defineProperty(document, 'activeElement', realActive); else document.activeElement = null;
 }
});

test('local playlist rows open their menu at the pointer and from Shift+F10', () => {
 resetDemo();
 menu.offsetWidth = 208; menu.offsetHeight = 170;
 const row = {
  dataset: { id: 'pl.golden-hour' }, classList: { contains: () => false }, focused: 0, matches: () => false,
  closest(sel) { return sel.includes('.plrow[data-act="go"]') ? row : null; },
  getBoundingClientRect: () => ({ left: 40, top: 320, right: 240, bottom: 372, width: 200, height: 52 }),
  focus() { this.focused += 1; }
 };
 const res = fire('contextmenu', { target: row, clientX: 70, clientY: 340 });
 assert.equal(res.prevented, true);
 assert.equal(menu.hidden, false);
 for (const mi of ['play', 'queue']) assert.match(menu.innerHTML, new RegExp('data-mi="' + mi + '"'));
 closeMenu();
 const res2 = fire('keydown', { target: row, key: 'ContextMenu' });
 assert.equal(res2.prevented, true);
 assert.equal(menu.hidden, false);
 assert.doesNotMatch(menu.innerHTML, /data-mi="open"|data-mi="shuffle"/, 'a click opens it, and its page has Shuffle');
 assert.match(menu.innerHTML, /data-mi="play"/);
 closeMenu();
});

test('main menu click returns focus to the opener or context row and closes the menu', () => {
 resetDemo();
 menu.offsetWidth = 208; menu.offsetHeight = 180;
 const realContains = document.body.contains;
 document.body.contains = () => true;
 try {
  const row = fakeRow('d101');
  fire('contextmenu', { target: row, clientX: 100, clientY: 200 });
  const item = { dataset: { mi: 'like' }, closest(sel) { return sel === '#menu [data-mi]' ? item : null; } };
  env.take();
  fire('click', { target: item });
  assert.equal(store.likes.has('d101'), true);
  assert.equal(menu.hidden, true);
  assert.ok(row.focused > 0, 'focus returns to the row after picking an item');
 } finally { document.body.contains = realContains; store.likes.delete('d101'); }
});

/* The redesigned search grid (views/search.js) draws local and Apple songs in .findRow and playlist cards in .findCard.
   These fixtures mirror the catalog() shape those rows and cards receive from expanded Apple search. */
const searchRef = (kind, id, ns = 'catalog') => ({ provider: 'appleMusic', namespace: ns, kind, id });
function searchFixture(appleId) {
 const golden = Lib.playlists.get('pl.golden-hour');
 return {
  songs: [
   { id: 'c007', title: 'Harbor', artist: 'North Hall', album: 'Shoreline', time: '3:00', src: 'local', pop: 30 },
   { id: 'c003', title: 'Harbor (Live)', artist: 'North Hall', album: 'Live', time: '4:00', src: 'local', pop: 25 },
   { id: appleId, title: 'Harbor Nights', artist: 'Apple Artist', album: 'Apple Album', time: '3:00', src: 'apple', pop: 20 }
  ],
  artists: [{ id: 'apple:artist:8001', name: 'Harbor Artist', srcs: ['apple'], pop: 20, ref: searchRef('artist', 'ar1'), catalogId: '8001' }],
  albums: [{ id: 'apple:album:9001', title: 'Harbor Album', artist: 'Apple Artist', year: '2025', src: 'apple', pop: 20, ref: searchRef('album', 'al1'), catalogId: '9001' }],
  playlists: [
   { id: 'apple:playlist:7001', name: 'Harbor Mix', owner: 'Apple Music', total: 5, songs: [], src: 'apple', pop: 20, ref: searchRef('playlist', 'p1'), catalogId: 'pl.harbor' },
   { id: 'apple:playlist:7002', name: 'Harbor Library', owner: 'Me', total: 3, songs: [], src: 'library', pop: 6, ref: searchRef('playlist', 'pLib', 'library'), catalogId: 'pl.lib' },
   { id: 'pl.golden-hour', name: 'Harbor Golden', songs: golden.songIds, total: golden.songIds.length, src: 'library', pop: 6 }
  ]
 };
}

test('the top result links the artist outside the play button and keeps the year separate', () => {
 resetDemo();
 const data = searchFixture('apple:9101');
 data.songs[0].year = '2019';
 const card = resultsHtml('harbor', data, 4).split('class="findCard findTop song"')[1].split('</section>')[0];
 assert.ok(card.includes('<span class="artistYear"> · 2019</span>'));
 assert.match(card, /class="findOpen">[\s\S]*?Harbor<\/strong>\s*<\/button><span class="findMeta">/);
 assert.ok(card.includes('<button class="textlink" data-act="go" data-route="artist" data-id="ar.north-hall" aria-label="North Hall, This PC artist page">North Hall</button>'));
});

test('redesigned search song rows and top song card show hearts and open working menus', () => {
 resetDemo();
 for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
 const appleId = appleTrackId({ identity: { catalog: '9101' }, title: 'Harbor Nights', artist: 'Apple Artist', album: 'Apple Album', durationMs: 180000 });
 const data = searchFixture(appleId);
 const html = resultsHtml('harbor', data, 4);
 // The local top result is a .findCard song card with its own heart and data-song for the context menu.
 assert.match(html, /<div class="findCard findTop song" data-accent="[^"]*" data-song="c007">/);
 assert.match(html, /<button class="heart findHeart" data-act="like" data-id="c007" aria-pressed="false" aria-label="Like Harbor">/);
 // The local row and the Apple transient row both keep their heart; the Apple heart names Banana, not Apple Music.
 assert.match(html, /<div class="findRow" data-song="c003">[\s\S]*?<button class="heart " data-act="like" data-id="c003" aria-pressed="false" aria-label="Like Harbor \(Live\)">/);
 assert.ok(html.includes('<div class="findRow" data-song="' + appleId + '">'));
 assert.ok(html.includes('data-act="like" data-id="' + appleId + '" data-like-key="apple:9101" aria-pressed="false" aria-label="Like Harbor Nights in Banana"'));
 // Right-click context menus resolve from the same data-song attributes on the new rows and top card.
 menu.offsetWidth = 208; menu.offsetHeight = 220;
 const appleRow = { dataset: { song: appleId }, classList: { contains: () => false }, closest(sel) { return sel === '[data-song]' ? appleRow : null; } };
 env.take();
 assert.equal(openContextMenuFor(appleRow, { x: 100, y: 140 }), true);
 let items = menu.innerHTML;
 for (const mi of ['next', 'queue', 'like']) assert.ok(items.includes('data-mi="' + mi + '"'), 'Apple search row menu has ' + mi);
 assert.doesNotMatch(items, /Go to album|Go to artist/, 'search rows without host links do not claim album or artist pages');
 const localRow = fakeRow('c003');
 assert.equal(openContextMenuFor(localRow, { x: 100, y: 140 }), true);
 items = menu.innerHTML;
 for (const label of ['Play next', 'Add to queue', 'Like song', 'Go to album', 'Go to artist']) assert.ok(items.includes('>' + label + '<'), label);
 const topCard = { dataset: { song: 'c007' }, classList: { contains: () => false }, closest(sel) { return sel === '[data-song]' ? topCard : null; } };
 assert.equal(openContextMenuFor(topCard, { x: 80, y: 90 }), true);
 assert.match(menu.innerHTML, /data-mi="next"[\s\S]*Play next/);
 // Clicking the Apple search heart goes through the shared local-like path, updates every matching row and never plays.
 const appleHeart = { dataset: { act: 'like', id: appleId }, disabled: false, closest(sel) { return sel === '[data-act]' ? appleHeart : null; } };
 const twoHearts = Array.from({ length: 2 }, () => ({ attrs: {}, cls: new Set(), setAttribute(k, v) { this.attrs[k] = v; }, classList: { add(c) { this.cls.add(c); }, remove(c) { this.cls.delete(c); } } }));
 for (const h of twoHearts) h.classList = { add: c => h.cls.add(c), remove: c => h.cls.delete(c) };
 const realQ = document.querySelectorAll;
 document.querySelectorAll = sel => sel === '.heart[data-like-key="apple:9101"]' ? twoHearts : [];
 try {
  env.take();
  fire('click', { target: appleHeart });
  assert.equal(store.appleLikes['9101'].title, 'Harbor Nights');
  assert.deepEqual(env.take().filter(([op]) => op === 'playNow' || op === 'playNext' || op === 'startList'), [], 'the search heart click never starts playback');
  assert.ok(twoHearts.every(h => h.attrs['aria-pressed'] === 'true'));
  assert.ok(twoHearts.every(h => h.cls.has('pop')));
 } finally { document.querySelectorAll = realQ; }
 const liked = resultsHtml('harbor', data, 4);
 assert.ok(liked.includes('data-like-key="apple:9101" aria-pressed="true" aria-label="Unlike Harbor Nights in Banana"'));
 for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
});

test('redesigned search playlist, album and artist cards open working menus with icons', () => {
 resetDemo();
 const beforeSaved = store.appleSaved;
 store.appleSaved = [];
 onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
 onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: 9, enabled: { search: true, playlistTracks: true, albumTracks: true } } });
 try {
  const data = searchFixture('x-missing');
  const html = resultsHtml('harbor', data, 4);
  const tokenFor = pred => { const hit = [...AB.reg].find(([, x]) => pred(x)); assert.ok(hit, 'a search card token exists'); return hit[0]; };
  const asCard = ai => {
   const btn = { dataset: { ai } };
   const card = { classList: { contains: () => false }, closest(sel) { return sel === '.findCard' ? card : null; }, querySelector(sel) { return sel.includes('findOpen') || sel.includes('findPlay') || sel.includes('data-ai') ? btn : null; } };
   return card;
  };
  menu.offsetWidth = 208; menu.offsetHeight = 220;
  // Apple catalog playlist card: Play, Add to queue and Save playlist.
  const catalogToken = tokenFor(x => x.ref?.kind === 'playlist' && x.name === 'Harbor Mix');
  const catalogTarget = appleContextTarget(asCard(catalogToken));
  assert.equal(catalogTarget.kind, 'playlist');
  assert.equal(catalogTarget.from, 'card');
  assert.equal(catalogTarget.item.catalogId, 'pl.harbor');
  env.take();
  assert.equal(openApplePlaylistContextMenu(catalogTarget, { x: 100, y: 140 }), true);
  let items = menu.innerHTML;
  for (const label of ['Play', 'Add to queue', 'Save playlist']) assert.ok(items.includes('>' + label + '<'), label);
  assertMenuIcons(items, 'search Apple playlist card');
  menu._onPick('save');
  assert.equal(store.appleSaved.length, 1);
  assert.equal(store.appleSaved[0].catalogId, 'pl.harbor');
  assert.equal('ref' in store.appleSaved[0], false, 'saving from search stores metadata only');
  // The Apple library playlist card never offers Save or Remove from sidebar.
  const libToken = tokenFor(x => x.ref?.kind === 'playlist' && x.name === 'Harbor Library');
  const libTarget = appleContextTarget(asCard(libToken));
  assert.equal(openApplePlaylistContextMenu(libTarget, { x: 80, y: 120 }), true);
  items = menu.innerHTML;
  for (const label of ['Play', 'Add to queue']) assert.ok(items.includes('>' + label + '<'), label);
  assert.doesNotMatch(items, /Save playlist|Remove from sidebar|data-mi="save"|data-mi="unsave"/);
  assertMenuIcons(items, 'search Apple library playlist card');
  // Apple album card in search: Play and Add to queue, with icons.
  const albumCard = asCard(tokenFor(x => x.ref?.kind === 'album'));
  const albumTarget = appleContextTarget(albumCard);
  assert.equal(albumTarget.kind, 'album');
  assert.equal(albumTarget.from, 'card');
  assert.equal(openContextMenuFor(albumCard, { x: 60, y: 70 }), true);
  items = menu.innerHTML;
  for (const label of ['Play', 'Add to queue']) assert.ok(items.includes('>' + label + '<'), label);
  assert.doesNotMatch(items, /Save playlist|Remove from sidebar|data-mi="save"|data-mi="unsave"/);
  assert.deepEqual(assertMenuIcons(items, 'search Apple album card'), ['play', 'queue', 'appleSave', 'appleFav']);
  // An Apple artist card in search only opens, and a click does that: no More button and no menu.
  assert.match(html, /data-route="appleArtist" data-id="8001"/);
  const artistBtn = { dataset: { act: 'go', route: 'appleArtist', id: '8001' } };
  const artistCard = {
   classList: { contains: () => false },
   closest(sel) { return sel === '.findCard' ? artistCard : null; },
   querySelector(sel) { return sel === '[data-act="go"][data-route="appleArtist"]' ? artistBtn : null; }
  };
  assert.equal(openContextMenuFor(artistCard, { x: 60, y: 70 }), false);
  assert.doesNotMatch(html, /aria-label="More options for Harbor Artist"/);
  // Local playlist card in the search grid uses the local playlist menu.
  const localCard = {
   classList: { contains: () => false },
   closest(sel) { return sel === '.findCard' ? localCard : sel === '[data-song]' ? null : null; },
   querySelector(sel) { return sel === '.findOpen' ? { dataset: { act: 'go', route: 'playlist', id: 'pl.golden-hour' } } : null; }
  };
  assert.equal(localPlaylistTarget(localCard).id, 'pl.golden-hour');
  assert.equal(openContextMenuFor(localCard, { x: 70, y: 90 }), true);
  items = menu.innerHTML;
  for (const label of ['Play', 'Add to queue']) assert.ok(items.includes('>' + label + '<'), label);
  assert.deepEqual(assertMenuIcons(items, 'search local playlist card'), ['play', 'queue']);
  // A local playlist card with a matching title is present in the rendered grid with a playlist route, not an Apple findOpen action.
  assert.match(html, /data-act="go" data-route="playlist" data-id="pl.golden-hour"/);
 } finally {
  onBridge({ op: 'appleStatus', payload: { state: 'signedOut' } });
  store.appleSaved = beforeSaved;
  save(); flushSave();
 }
});

test('heart pop animation restarts on every click through a forced reflow', () => {
 resetDemo();
 for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
 const id = appleTrackId({ identity: { catalog: '8202' }, title: 'Pop Again', artist: 'Artist', album: 'Album', durationMs: 120000 });
 const events = [];
 const makeHeart = () => {
  const cls = new Set();
  return {
   attrs: {}, cls, setAttribute(k, v) { this.attrs[k] = v; },
   classList: {
    remove(c) { cls.delete(c); events.push('remove:' + c); },
    add(c) { cls.add(c); events.push('add:' + c); }
   },
   get offsetWidth() { events.push('reflow'); return 32; }
  };
 };
 const hearts = [makeHeart(), makeHeart()];
 const realQ = document.querySelectorAll;
 document.querySelectorAll = sel => sel === '.heart[data-like-key="apple:8202"]' ? hearts : [];
 // A like pops and bursts; an unlike only pops. The first click likes, the second unlikes, the third likes again.
 const popOn = ['remove:pop', 'remove:burst', 'reflow', 'add:pop', 'add:burst'], popOff = ['remove:pop', 'remove:burst', 'reflow', 'add:pop'];
 const expectedOn = [...popOn, ...popOn], expectedOff = [...popOff, ...popOff];
 try {
  toggleLike(id);
  assert.deepEqual(events, expectedOn, 'first click (a like) removes, reflows and adds pop and burst on each heart');
  assert.ok(hearts.every(h => h.cls.has('pop')));
  events.length = 0;
  toggleLike(id);
  assert.deepEqual(events, expectedOff, 'second click (an unlike) removes, reflows and adds pop again, without the burst');
  assert.ok(hearts.every(h => h.cls.has('pop')), 'pop is present after the second click too');
  assert.ok(hearts.every(h => h.attrs['aria-pressed'] === 'false'));
  events.length = 0;
  toggleLike(id);
  assert.deepEqual(events, expectedOn, 'third click restarts once more, with the burst');
 } finally {
  document.querySelectorAll = realQ;
  for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
 }
});

test('native context menu stays on inputs inside song rows and contenteditable playlist titles in headers', () => {
 resetDemo();
 menu.offsetWidth = 208; menu.offsetHeight = 180;
 const row = fakeRow('d101');
 const input = {
  tagName: 'INPUT', isContentEditable: false,
  closest(sel) {
   if (sel === '[data-song]') return row;
   if (sel.includes('input')) return input;
   return null;
  }
 };
 let res = fire('contextmenu', { target: input, clientX: 90, clientY: 130 });
 assert.equal(res.prevented, false, 'an input inside a song row keeps the native menu');
 assert.equal(menu.hidden, true);
 assert.equal(openContextMenuFor(input, { x: 90, y: 130 }), false);
 // A contenteditable playlist title inside the detail header must not open the playlist menu.
 const more = { dataset: { id: 'pl.golden-hour', act: 'more', kind: 'playlist' } };
 const colhead = {
  classList: { contains: () => false },
  closest(sel) { return sel === '.colhead' ? colhead : null; },
  querySelector(sel) { return sel === 'button[data-act="more"][data-kind="playlist"]' ? more : null; }
 };
 const title = {
  tagName: 'SPAN', id: 'plTitle', isContentEditable: true,
  closest(sel) { return sel === '.colhead' ? colhead : null; }
 };
 res = fire('contextmenu', { target: title, clientX: 180, clientY: 210 });
 assert.equal(res.prevented, false, 'a contenteditable playlist title keeps the native menu');
 assert.equal(menu.hidden, true);
 assert.equal(openContextMenuFor(title, { x: 180, y: 210 }), false);
 // The same header outside the editable title still opens its playlist menu, so the guard is what blocked the title.
 const header = {
  classList: { contains: () => false },
  closest(sel) { return sel === '.colhead' ? colhead : null; }
 };
 res = fire('contextmenu', { target: header, clientX: 180, clientY: 210 });
 assert.equal(res.prevented, true, 'the playlist header opens its menu outside the editable title');
 assert.equal(menu.hidden, false);
 assert.deepEqual(assertMenuIcons(menu.innerHTML, 'playlist page'), ['next', 'queue'], 'the menu of its More button');
 closeMenu();
});

test('Apple likes keep the newest 500 entries in memory and in persisted state', () => {
 resetDemo();
 for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
 const ids = [];
 try {
  for (let i = 30000; i < 30505; i++) {
   const id = appleTrackId({ identity: { catalog: String(i) }, title: 'Cap ' + i, artist: 'Artist', album: 'Album', durationMs: 100000 });
   ids.push(id);
   toggleLike(id);
  }
  assert.equal(Object.keys(store.appleLikes).length, 500, 'the live store keeps 500 Apple likes');
  for (let i = 30000; i < 30005; i++) assert.equal(store.appleLikes[String(i)], undefined, 'oldest like ' + i + ' was trimmed');
  assert.equal(store.appleLikes['30005'].title, 'Cap 30005');
  assert.equal(store.appleLikes['30504'].title, 'Cap 30504');
  flushSave();
  const raw = JSON.parse(localStorage.getItem(KEY));
  assert.equal(Object.keys(raw.appleLikes).length, 500, 'the persisted store keeps 500 Apple likes');
  assert.equal(raw.appleLikes['30000'], undefined);
  assert.equal(raw.appleLikes['30504'].title, 'Cap 30504');
  assert.ok(raw.appleLikes['30504'].likedAt > raw.appleLikes['30005'].likedAt, 'newest like has the newest stamp');
  // One more like drops the next oldest and the saved list still has 500 entries.
  const extra = appleTrackId({ identity: { catalog: '30505' }, title: 'Cap 30505', artist: 'Artist', album: 'Album', durationMs: 100000 });
  ids.push(extra);
  toggleLike(extra);
  flushSave();
  const rawAgain = JSON.parse(localStorage.getItem(KEY));
  assert.equal(Object.keys(rawAgain.appleLikes).length, 500);
  assert.equal(rawAgain.appleLikes['30005'], undefined);
  assert.equal(rawAgain.appleLikes['30505'].title, 'Cap 30505');
  assert.equal(isLikedSong(ids[0]), false);
  assert.equal(isLikedSong(extra), true);
 } finally {
  for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
  const created = new Set(Array.from({ length: 506 }, (_, i) => String(30000 + i)));
  for (const s of [...Lib.songs.values()]) if (s.apple && s.identity && created.has(s.identity.catalog)) Lib.songs.delete(s.id);
  for (const [k, id] of [...Lib.byIdent]) if (!Lib.songs.has(id)) Lib.byIdent.delete(k);
  save(); flushSave();
 }
});

test('every working song and local playlist menu item carries a small icon, including unavailable rows', () => {
 resetDemo();
 for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
 store.likes.delete('d101');
 menu.offsetWidth = 208; menu.offsetHeight = 220;
 assert.equal(openContextMenuFor(fakeRow('d101'), { x: 100, y: 200 }), true);
 const want = items => items.filter(x => x !== '-' && !x.heading).map(x => x.id);
 assert.deepEqual(assertMenuIcons(menu.innerHTML, 'local song'), want(songMenuItems('d101', { playable: true })));
 assert.equal(labelsOf(songMenuItems('d101', { playable: true })).length, want(songMenuItems('d101', { playable: true })).length);
 // Unavailable row: only working items remain, each with its own icon and no dead play icon.
 assert.equal(openSongContextMenu('d101', { x: 100, y: 200 }, { playable: false }), true);
 assert.deepEqual(assertMenuIcons(menu.innerHTML, 'unavailable local song'), want(songMenuItems('d101', { playable: false })));
 assert.doesNotMatch(menu.innerHTML, /data-mi="play"|data-mi="next"|data-mi="queue"/);
 // Apple catalog song: Like and Unlike both have an icon, and the label/icon switch with state.
 const appleId = appleTrackId({ identity: { catalog: '7777' }, title: 'Icon Apple Hit', artist: 'Artist', album: 'Album', durationMs: 120000 });
 assert.equal(openSongContextMenu(appleId, { x: 100, y: 200 }), true);
 assert.deepEqual(assertMenuIcons(menu.innerHTML, 'Apple song like'), ['next', 'queue', 'like', 'block', 'info', 'share']);
 assert.match(menu.innerHTML, /data-mi="like"[\s\S]*?Like song/);
 toggleLike(appleId);
 assert.equal(openSongContextMenu(appleId, { x: 100, y: 200 }), true);
 assert.deepEqual(assertMenuIcons(menu.innerHTML, 'Apple song unlike'), ['next', 'queue', 'like', 'block', 'info', 'share']);
 assert.match(menu.innerHTML, /data-mi="like"[\s\S]*?Unlike song/);
 toggleLike(appleId);
 // Local playlist context menu items all carry icons and separators stay plain.
 assert.equal(openLocalPlaylistContextMenu('pl.golden-hour', { x: 100, y: 200 }), true);
 assert.deepEqual(assertMenuIcons(menu.innerHTML, 'local playlist'), ['play', 'queue']);
 closeMenu();
});

test('visible More buttons render on song rows, Up next rows and cards, then open, dismiss and return focus', () => {
 resetDemo();
 store.likes.delete('d101');
 menu.offsetWidth = 208; menu.offsetHeight = 220;
 const table = trackTable(['d101', 'c007'], { key: 'more-test', ids: ['d101', 'c007'], src: null }, { covers: false });
 assert.match(table, /<span class="lkacts"><button class="heart [^"]*"[\s\S]*?<\/button><button class="iconbtn" data-act="rowMore" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Salt Lines">[\s\S]*?<\/button><\/span>/);
 const card = songCard('d101');
 assert.match(card, /<button class="iconbtn cardmore" data-act="rowMore" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Salt Lines">/);
 const appleId = appleTrackId({ identity: { catalog: '9301' }, title: 'Harbor Overflow', artist: 'Apple Artist', album: 'Apple Album', durationMs: 180000 });
 const results = resultsHtml('harbor', searchFixture(appleId), 4);
 assert.match(results, /<div class="findRow" data-song="c003">[\s\S]*?<span class="findacts"><button class="heart [^"]*"[\s\S]*?<button class="iconbtn" data-act="rowMore" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Harbor \(Live\)">/);
 assert.match(results, /<div class="findCard findTop song"[^>]*>[\s\S]*?<button class="iconbtn cardmore" data-act="rowMore" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Harbor">/);
 // Up next row markup
 const oldUp = S.up; S.up = [{ key: 7, song: 'd101' }];
 try { renderNP(); } finally { S.up = oldUp; }
 const np = env.el('#np').innerHTML;
 assert.match(np, /<div class="uprow" role="listitem" data-song="d101">[\s\S]*?<button class="iconbtn" data-act="rowMore" data-key="7" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Salt Lines">/);
 // CSS: hidden at rest, visible on hover/focus/expanded and always visible on touch/narrow layouts.
 const css = read('ui/styles/playlists.css'), player = read('ui/styles/player.css'), search = read('ui/styles/search.css'), resp = read('ui/styles/responsive.css');
 assert.match(css, /\.menu \.mi-ic svg\{width:14px;height:14px\}/);
 assert.match(player, /\.uprow:hover \.iconbtn,\.uprow:focus-within \.iconbtn,\.uprow \.iconbtn\[aria-expanded="true"\],\.uprow\.hv \.iconbtn\{opacity:1\}/);
 assert.match(search, /\.findCard:hover \.cardmore,\.findCard:focus-within \.cardmore,\.findCard \.cardmore\[aria-expanded="true"\],\.findCard\.hv \.cardmore\{opacity:1\}/);
 assert.match(search, /\.findRow:hover \.findacts \.iconbtn,\.findRow:focus-within \.findacts \.iconbtn,\.findRow \.findacts \.iconbtn\[aria-expanded="true"\],\.findRow\.hv \.findacts \.iconbtn\{opacity:1\}/);
 assert.match(resp, /\.tt \.lk \.iconbtn,\.cardmore,\.findCard \.cardmore,\.findRow \.findacts \.iconbtn\{opacity:1;transform:none\}/);
 // Clicking the focusable More button opens the same song menu anchored to it, toggles aria-expanded, never plays the row,
 // and Escape or picking an item returns focus to the button.
 const row = fakeRow('d101');
 let expanded = 'false';
 const btn = {
  dataset: { act: 'rowMore' }, focused: 0,
  getAttribute(n) { return n === 'aria-expanded' ? expanded : null; },
  setAttribute(n, v) { if (n === 'aria-expanded') expanded = v; },
  getBoundingClientRect: () => ({ left: 300, top: 200, right: 328, bottom: 228, width: 28, height: 28 }),
  focus() { this.focused += 1; },
  closest(sel) {
   if (sel === '[data-act]') return btn;
   if (sel === '[data-song]') return row;
   if (sel === '[aria-expanded="true"]' && expanded === 'true') return btn;
   return null;
  }
 };
 const realContains = document.body.contains;
 document.body.contains = () => true;
 try {
  env.take(); menu.hidden = true;
  fire('click', { target: btn });
  assert.equal(menu.hidden, false);
  assert.equal(expanded, 'true');
  assert.deepEqual(assertMenuIcons(menu.innerHTML, 'overflow song menu'), songMenuItems('d101', { playable: true }).filter(x => x !== '-' && !x.heading).map(x => x.id));
  assert.deepEqual(env.take().filter(([op]) => op === 'playNow' || op === 'playNext' || op === 'startList'), [], 'opening the overflow menu does not play the row');
  // Clicking the same button again dismisses and focuses the button.
  fire('click', { target: btn });
  assert.equal(menu.hidden, true);
  assert.equal(expanded, 'false');
  assert.equal(btn.focused, 1);
  // Reopen; Escape closes and returns focus.
  fire('click', { target: btn });
  assert.equal(menu.hidden, false);
  fire('keydown', { target: btn, key: 'Escape' });
  assert.equal(menu.hidden, true);
  assert.equal(expanded, 'false');
  assert.equal(btn.focused, 2);
  // Reopen; picking a menu item runs it and returns focus to the button.
  fire('click', { target: btn });
  const item = { dataset: { mi: 'like' }, closest(sel) { return sel === '#menu [data-mi]' ? item : null; } };
  fire('click', { target: item });
  assert.equal(menu.hidden, true);
  assert.equal(btn.focused, 3);
  assert.equal(store.likes.has('d101'), true);
 } finally { document.body.contains = realContains; closeMenu(); store.likes.delete('d101'); }
});

test('queue rows open a working menu with icons and unavailable rows keep only real actions', () => {
 resetDemo();
 menu.offsetWidth = 208; menu.offsetHeight = 220;
 const oldUp = S.up;
 S.up = [{ key: 7, song: 'd101' }, { key: 8, song: 'd102', unavailable: 'fileMissing' }];
 try {
  const makeRow = (key, songId, unavailable) => {
   const btn = { dataset: { act: 'rowMore', key: String(key), ...(unavailable ? { unavailable: 'true' } : {}) } };
   const row = {
    dataset: { song: songId }, classList: { contains: () => false },
    querySelector(sel) { return sel === '[data-act="rowMore"][data-key]' ? btn : null; },
    closest(sel) { return sel === '.uprow' ? row : null; }
   };
   return { row, btn };
  };
  const a = makeRow(7, 'd101', false);
  assert.equal(openContextMenuFor(a.row, { x: 100, y: 140 }), true);
  let ids = assertMenuIcons(menu.innerHTML, 'available queue row');
  assert.deepEqual(ids, ['remove', 'block'], 'a click on the row plays it');
  assert.match(menu.innerHTML, /data-mi="remove"[\s\S]*?Remove from queue/);
  assert.equal(runQueuePick({ key: 7, song: 'd101' }, 'play'), false);
  closeMenu();
  env.take();
  assert.equal(openQueueContextMenu({ key: 7, song: 'd101' }, { x: 100, y: 140 }), true);
  menu._onPick('remove');
  assert.deepEqual(env.take().slice(-1), [['remove', { entry: 7 }]]);
  const u = makeRow(8, 'd102', true);
  assert.equal(openContextMenuFor(u.row, { x: 100, y: 140 }), true);
  ids = assertMenuIcons(menu.innerHTML, 'unavailable queue row');
  assert.deepEqual(ids, ['remove', 'block']);
  const drawn = upRowHtml(S.up[1], 1, S.up);
  assert.match(drawn, /data-act="skipU" data-key="8"[^>]*>Skip</);
  assert.match(drawn, /data-act="retryU" data-key="8"[^>]*>Retry</);
  // The Up next row More button uses the same queue menu, toggles expanded and returns focus on Escape.
  let expanded = 'false';
  const upBtn = {
   dataset: { act: 'rowMore', key: '7' }, focused: 0,
   getAttribute(n) { return n === 'aria-expanded' ? expanded : null; },
   setAttribute(n, v) { if (n === 'aria-expanded') expanded = v; },
   getBoundingClientRect: () => ({ left: 300, top: 100, right: 328, bottom: 128 }),
   focus() { this.focused += 1; },
   closest(sel) {
    if (sel === '.uprow') return a.row;
    if (sel === '[data-act]') return upBtn;
    if (sel === '[aria-expanded="true"]' && expanded === 'true') return upBtn;
    return null;
   }
  };
  a.row.querySelector = sel => sel === '[data-act="rowMore"][data-key]' ? upBtn : null;
  const realContains = document.body.contains;
  document.body.contains = () => true;
  try {
   menu.hidden = true; env.take();
   fire('click', { target: upBtn });
   assert.equal(menu.hidden, false);
   assert.equal(expanded, 'true');
   assert.deepEqual(assertMenuIcons(menu.innerHTML, 'queue overflow'), ['remove', 'block']);
   assert.deepEqual(env.take().filter(([op]) => op === 'playNow' || op === 'playNext' || op === 'startList' || op === 'jump' || op === 'remove'), [], 'opening the queue overflow menu does not change playback');
   fire('keydown', { target: upBtn, key: 'Escape' });
   assert.equal(menu.hidden, true);
   assert.equal(expanded, 'false');
   assert.equal(upBtn.focused, 1);
  } finally { document.body.contains = realContains; closeMenu(); }
  // An entry without a safe host key has no working custom action and keeps the native menu.
  const bad = { dataset: { song: 'd101' }, closest(sel) { return sel === '.uprow' ? bad : null; }, querySelector() { return null; } };
  assert.equal(openContextMenuFor(bad, { x: 10, y: 10 }), false);
 } finally { S.up = oldUp; closeMenu(); }
});

test('Apple album cards open working menus from their More buttons and context menus, with native inputs bypassed', () => {
 resetDemo();
 onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
 onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: 12, enabled: { search: true, playlistTracks: true, albumTracks: true } } });
 try {
  const ref = (kind, id, ns = 'catalog') => ({ provider: 'appleMusic', namespace: ns, kind, id });
  menu.offsetWidth = 208; menu.offsetHeight = 220;
  // Apple song card More opens the shared song menu with icons.
  const songId = appleTrackId({ identity: { catalog: 'ctxsong' }, title: 'Context Song', artist: 'Artist', album: 'Album', durationMs: 120000 });
  let songExpanded = 'false';
  const songMore = {
   dataset: { ai: appleReg({ item: { kind: 'song', sid: songId, track: { title: 'Context Song' }, availability: 'playable' }, entry: null }), act: 'appleMore' },
   getAttribute(n) { return n === 'aria-expanded' ? songExpanded : null; }, setAttribute(n, v) { if (n === 'aria-expanded') songExpanded = v; },
   getBoundingClientRect: () => ({ left: 300, top: 120, right: 328, bottom: 148 }), focus() {}
  };
  assert.equal(browseAct('appleMore', songMore), true);
  assert.equal(menu.hidden, false);
  assert.deepEqual(assertMenuIcons(menu.innerHTML, 'Apple song card More'), ['next', 'queue', 'like', 'addTo', 'block', 'info', 'share']);
  closeMenu();
  // Apple album card: right-click and the visible More button offer the same.
  const item = { kind: 'card', ref: ref('album', 'alctx'), title: 'Context Album', subtitle: 'Context Artist', genre: 'Rock', trackCount: 8, catalogId: 'ctxalbum' };
  const token = appleReg({ item, entry: null });
  let expanded = 'false';
  const moreBtn = {
   dataset: { ai: token, act: 'appleMore' },
   getAttribute(n) { return n === 'aria-expanded' ? expanded : null; }, setAttribute(n, v) { if (n === 'aria-expanded') expanded = v; },
   getBoundingClientRect: () => ({ left: 300, top: 120, right: 328, bottom: 148 }), focus() {}
  };
  const card = {
   classList: { contains: () => false },
   closest(sel) { return sel === '.card.acard, .card.aplcard' ? card : null; },
   querySelector(sel) { return sel.includes('appleOpen') || sel.includes('applePlay') || sel.includes('appleMore') || sel.includes('data-ai') ? moreBtn : null; }
  };
  const target = appleContextTarget(card);
  assert.equal(target.kind, 'album');
  assert.equal(target.from, 'card');
  assert.equal(openContextMenuFor(card, { x: 100, y: 140 }), true);
  let ids = assertMenuIcons(menu.innerHTML, 'Apple album card');
  assert.deepEqual(ids, ['play', 'queue', 'appleSave', 'appleFav']);
  for (const label of ['Play', 'Add to queue']) assert.ok(menu.innerHTML.includes('>' + label + '<'), label);
  assert.doesNotMatch(menu.innerHTML, /Save playlist|Remove from sidebar|data-mi="save"|data-mi="unsave"/);
  closeMenu();
  // The card More button opens the same menu, not the old queue-only item menu.
  assert.equal(browseAct('appleMore', moreBtn), true);
  assert.equal(menu.hidden, false);
  assert.equal(expanded, 'true');
  ids = assertMenuIcons(menu.innerHTML, 'Apple album card More');
  assert.deepEqual(ids, ['play', 'queue', 'appleSave', 'appleFav']);
  closeMenu();
  // The Apple album detail header has the same menu.
  const headerMore = { dataset: { ai: appleReg({ collection: ref('album', 'alctx'), title: 'Context Album', sub: 'Context Artist', genre: 'Rock', trackCount: null }) } };
  const colhead = {
   classList: { contains: () => false },
   closest(sel) { return sel === '.colhead' ? colhead : null; },
   querySelector(sel) { return sel === '[data-act="appleMore"]' ? headerMore : null; }
  };
  const headTarget = appleContextTarget(colhead);
  assert.equal(headTarget.kind, 'album');
  assert.equal(headTarget.from, 'collection');
  assert.equal(openAppleAlbumContextMenu(headTarget, { x: 80, y: 90 }), true);
  ids = assertMenuIcons(menu.innerHTML, 'Apple album header');
  assert.deepEqual(ids, ['play', 'queue', 'appleSave', 'appleFav']);
  closeMenu();
  // An Apple artist card only opens, and a click does that.
  const artistBtn = { dataset: { act: 'go', route: 'appleArtist', id: 'ctxartist' } };
  const artistCard = {
   classList: { contains: () => false },
   closest(sel) { return sel === '.findCard' ? artistCard : null; },
   querySelector(sel) { return sel === '[data-act="go"][data-route="appleArtist"]' ? artistBtn : null; }
  };
  assert.equal(openContextMenuFor(artistCard, { x: 60, y: 70 }), false);
  assert.equal(menu.hidden, true);
  // Inputs and contenteditable titles keep the native menu even when nested inside Apple album cards or headers.
  closeMenu();
  const input = { tagName: 'INPUT', isContentEditable: false, closest(sel) { if (sel === '.card.acard, .card.aplcard') return card; if (sel.includes('input')) return input; return null; } };
  let res = fire('contextmenu', { target: input, clientX: 50, clientY: 60 });
  assert.equal(res.prevented, false);
  assert.equal(menu.hidden, true);
  const title = { tagName: 'SPAN', isContentEditable: true, closest(sel) { return sel === '.colhead' ? colhead : null; } };
  res = fire('contextmenu', { target: title, clientX: 60, clientY: 70 });
  assert.equal(res.prevented, false);
  assert.equal(menu.hidden, true);
  assert.equal(isNativeContextTarget(input), true);
  assert.equal(isNativeContextTarget(title), true);
 } finally { onBridge({ op: 'appleStatus', payload: { state: 'signedOut' } }); closeMenu(); }
});

test('artist top songs and Home playlist cards show More and open their menus, Apple artist circles only open', async () => {
 resetDemo();
 const { viewArtist } = await import('../../ui/js/views/artist.js');
 const { viewHome } = await import('../../ui/js/views/home.js');
 menu.offsetWidth = 208; menu.offsetHeight = 220;
 // Local artist top songs: every big row gets a focusable More beside it that carries the song and opens the shared song menu.
 Lib.artists.set('ar.mae-ellis', {id: 'ar.mae-ellis', name: 'Mae Ellis', avatar: ['#2C4A60', '#C7D6E2', '#142330']});
 const artistHtml = viewArtist('ar.mae-ellis');
 assert.match(artistHtml, /<div class="toprow" role="listitem"><div class="bigrow[^"]*linked" data-song="([^"]+)"><button class="bighit" data-act="playTop" data-ctx="[^"]+" data-id="[^"]+"/);
 const topSong = /<span class="topacts"><button class="iconbtn topmore" data-act="rowMore" data-song="([^"]+)" aria-haspopup="menu" aria-expanded="false" aria-label="More options for [^"]+">/.exec(artistHtml)[1];
 const topMore = fakeRow(topSong, { dataset: { act: 'rowMore', song: topSong }, classList: { contains: () => false } });
 topMore.setAttribute = () => {}; topMore.getAttribute = () => null;
 const moreTap = (dataset, closest) => ({ dataset, closest, setAttribute() {}, getAttribute() { return null; }, focus() {}, getBoundingClientRect: () => ({ left: 100, top: 100, right: 128, bottom: 128, width: 28, height: 28 }) });
 const realContains = document.body.contains;
 document.body.contains = () => true;
 try {
  closeMenu(); env.take();
  assert.equal(openContextMenuFor(topMore, null, { btn: topMore, returnTo: topMore }), true);
  assert.equal(menu.hidden, false);
  assert.deepEqual(assertMenuIcons(menu.innerHTML, 'artist top song More'), songMenuItems(topSong, { playable: true }).filter(x => x !== '-' && !x.heading).map(x => x.id));
  closeMenu();
  // Home playlist cards: the More button beside the card button opens the local playlist menu.
  const home = viewHome();
  assert.match(home, /<div class="plcardwrap"><button class="plcard" data-act="go" data-route="playlist" data-id="([^"]+)">/);
  assert.match(read('ui/styles/collections.css'), /\.plcardwrap>\.plcard\{width:100%;padding-right:48px\}/, 'the card keeps room for More, so a long title does not run under the button');
  const plId = /<div class="plcardwrap"><button class="plcard" data-act="go" data-route="playlist" data-id="([^"]+)"/.exec(home)[1];
  assert.match(home, new RegExp('data-id="' + plId + '">[\\s\\S]*?</button><button class="iconbtn cardmore" data-act="rowMore" aria-haspopup="menu" aria-expanded="false" aria-label="More options for '));
  const inner = { dataset: { id: plId, act: 'go', route: 'playlist' } };
  const wrap = { querySelector(sel) { return sel === '.plcard[data-act="go"][data-route="playlist"]' ? inner : null; } };
  const plMore = moreTap({ act: 'rowMore' }, sel => sel === '.plcardwrap' ? wrap : null);
  assert.equal(openContextMenuFor(plMore, null, { btn: plMore, returnTo: plMore }), true);
  assert.equal(menu.hidden, false);
  assert.deepEqual(assertMenuIcons(menu.innerHTML, 'Home playlist card'), ['play', 'queue']);
  closeMenu();
  // Apple artist circles have no menu: a click opens the artist's page or albums list.
  onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
  onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: 13, enabled: { libraryArtists: true, artistAlbums: true } } });
  const item = { kind: 'card', ref: { provider: 'appleMusic', namespace: 'library', kind: 'artist', id: 'lib7' }, title: 'Library Artist' };
  const token = appleReg({ item, entry: null });
  const openBtn = { dataset: { ai: token } };
  const circ = {
   classList: { contains: () => false },
   closest(sel) { return sel === '.circ' ? circ : sel === '.plcardwrap' ? null : null; },
   querySelector(sel) { return sel === '[data-ai]' ? openBtn : null; }
  };
  const circleMore = moreTap({ act: 'rowMore' }, sel => sel === '.circ' ? circ : sel === '.plcardwrap' ? null : null);
  assert.equal(openContextMenuFor(circleMore, { x: 9, y: 9 }), false);
  const goBtn = { dataset: { act: 'go', route: 'appleArtist', id: '8004' } };
  const fans = {
   classList: { contains: () => false },
   closest(sel) { return sel === '.circ' ? fans : null; },
   querySelector(sel) { return sel === '[data-act="go"][data-route="appleArtist"]' ? goBtn : null; }
  };
  const fansMore = moreTap({ act: 'rowMore' }, sel => sel === '.circ' ? fans : null);
  assert.equal(openContextMenuFor(fansMore, { x: 9, y: 9 }), false);
  assert.equal(menu.hidden, true);
 } finally {
  document.body.contains = realContains;
  onBridge({ op: 'appleStatus', payload: { state: 'signedOut' } });
  closeMenu();
 }
});

test('mouse Back and Forward leave the page alone behind a dialog', () => {
 resetDemo();
 router.go({ name: 'library' }, { focus: false });
 const query = document.querySelector;
 let open = true;
 // The stand-in page finds an element for any selector, so whether a dialog is open is answered here.
 document.querySelector = s => s === 'dialog[open]' ? (open ? {} : null) : query(s);
 try {
  assert.equal(fire('mouseup', { button: 3 }).prevented, true);
  assert.equal(router.route.name, 'library', 'Back is held while a dialog is open');
  open = false;
  fire('mouseup', { button: 3 });
  assert.equal(router.route.name, 'home', 'Back works again once it is closed');
  fire('mouseup', { button: 4 });
  assert.equal(router.route.name, 'library');
 } finally { document.querySelector = query; }
});

test('pages made from the library say it is loading until it arrives', async () => {
 const { renderView } = await import('../../ui/js/views/index.js');
 resetDemo();
 loadLibrary({ loading: true, local: true, artists: [], albums: [], songs: [], playlists: [] });
 try {
  for (const name of ['home', 'library', 'liked']) {
   setRoute({ name }); renderView();
   assert.match(env.el('#view').innerHTML, /Loading your library/, name);
  }
  // The host refusing the first request ends the wait with a plain message.
  const { requestLibrary, onBridge, LIB } = await import('../../ui/js/host.js');
  Object.assign(LIB, { got: false, left: 1, at: -Infinity });
  requestLibrary();
  onBridge({ op: 'error', payload: { code: 'notAllowed' } });
  assert.match(env.el('#view').innerHTML, /could not load your library/);
 } finally { resetDemo(); }
 renderView();
 assert.doesNotMatch(env.el('#view').innerHTML, /Loading your library/);
});

test('right click on the playing song in the play bar, Now playing or full screen opens its song menu', () => {
 resetDemo();
 const before = S.cur;
 S.cur = { key: 'k', song: 'd101' };
 for (const part of ['#barNow .barcover', '#barNow .tl', '#sideCover', '#np .nptitle', '#fs .fs-art']) {
  const el = { closest: sel => sel.split(', ').includes(part) ? el : null, getBoundingClientRect: () => ({ left: 10, top: 10, right: 50, bottom: 50, width: 40, height: 40 }), focus() {} };
  closeMenu();
  assert.equal(openContextMenuFor(el, { x: 20, y: 20 }), true, part);
  const ids = assertMenuIcons(menu.innerHTML, part);
  assert.deepEqual(ids.slice(0, 2), ['addTo', 'radio'], part);
  for (const gone of ['play', 'next', 'queue', 'like']) assert.ok(!ids.includes(gone), part + ' ' + gone);
 }
 closeMenu();
 S.cur = before;
});

test('going to a page closes full screen, so the page is not left hidden behind it', async () => {
 resetDemo();
 const fs = await import('../../ui/js/player/fullscreen.js');
 fs.openFullscreen();
 assert.equal(fs.fsOpen(), true);
 router.go({ name: 'album', id: 'al.shoreline' });
 assert.equal(fs.fsOpen(), false);
});

test('full screen links the album of a song whose album has a page', async () => {
 resetDemo();
 const fs = await import('../../ui/js/player/fullscreen.js');
 assert.match(fs.headHtml(Lib.songs.get('d101')), /data-act="go" data-route="album" data-id="al\.[^"]+">/);
});
