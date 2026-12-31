// Apple Music in a Banana for Mac that came with the player for it. The app says so with the first appleStatus: from then on the
// page has what Windows has, in the same words with "Mac" for "PC". Without one it stays as macScreens and macAppleLikes test it.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { installEnv, localLibrary, onMac } from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1000; globalThis.innerHeight = 800;
const { A, LIB, SET, hasOp, onBridge } = await import('../../ui/js/host.js');
LIB.got = true; SET.got = true;
const { AP, appleSignIn } = await import('../../ui/js/apple.js');
const { STATES, REASONS } = await import('../../ui/js/logic/appleWire.js');
const { store } = await import('../../ui/js/state.js');
const { songMenuItems } = await import('../../ui/js/actions.js');
const { setRoute } = await import('../../ui/js/router.js');
const { renderView } = await import('../../ui/js/views/index.js');
const { viewLiked } = await import('../../ui/js/views/library.js');
const { measureCols } = await import('../../ui/js/views/shared.js');
const { searchAction, searchSource } = await import('../../ui/js/views/search.js');
const { SECTIONS, outputNote, sectionHtml } = await import('../../ui/js/views/settings.js');

env.el('#view').clientWidth = 1340;
measureCols();
const LIKED = { name: 'liked' }, APPLE = 'appleLike:42';
const settings = (extra = {}) => onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 3, skipped: {} }, openAtStartup: false, discord: false, autoUpdate: true, locked: ['discord'], appleArtistLook: null, ...extra } });
const status = (state, extra = {}) => onBridge({ op: 'appleStatus', payload: { state, ...extra } });
const card = () => sectionHtml('accounts').split('<div class="krow').find(row => row.includes('>Apple Music<')) || '';
/** As a page that has just loaded: the app has said nothing about Apple Music. */
function start() {
  Object.assign(AP, { status: null, sent: null });
  store.appleLikes['42'] = { catalog: '42', title: 'From Apple', artist: 'Band', album: '', durationMs: 200000, likedAt: 1 };
  onBridge({ op: 'library', payload: localLibrary([{ id: 'al.one', size: 3 }]) });
  settings();
  setRoute(LIKED);
  env.take();
}
function bridgeOps() {
  const window = vm.createContext({ location: { origin: 'banana://localhost' }, ipc: { postMessage() {} } });
  window.window = window;
  vm.runInContext(readFileSync(new URL('../../crates/banana-ipc/src/bridge.js', import.meta.url), 'utf8') + '("banana://localhost");', window);
  return Object.keys(window.banana);
}

test('a Mac enables Apple Music operations after the first status', () => {
  onMac(() => {
    start();
    const ops = bridgeOps();
    const apple = ops.filter(op => op.startsWith('apple'));
    const other = ops.filter(op => !op.startsWith('apple'));
    const before = other.filter(op => !hasOp(op));
    assert.ok(apple.length > 10);
    assert.ok(apple.every(op => !hasOp(op)));
    // Artist art on Spotify and SoundCloud pages asks Apple without the player.
    for (const op of ['artistLook', 'artistLookMotion']) assert.ok(other.includes(op) && !before.includes(op), op);
    for (const state of STATES) {
      start();
      status(state);
      assert.ok(apple.every(hasOp), state);
      assert.deepEqual(other.filter(op => !hasOp(op)), before, state);
    }
  });
});

test('a list that is open is drawn again with the first status, and its Apple Music songs play', () => {
  onMac(() => {
    start();
    renderView();
    const view = env.el('#view'), row = () => new RegExp('<tr[^>]*data-song="' + APPLE + '"[^>]*>[\\s\\S]*?</tr>').exec(view.innerHTML)[0];
    assert.match(row(), /data-unavailable="true"/);
    status('connected', { storefront: 'us' });
    assert.doesNotMatch(row(), /data-unavailable|\boff\b| disabled/);
    assert.doesNotMatch(view.innerHTML, /available on Mac/);
    assert.ok(songMenuItems(APPLE).some(item => item.label === 'Play next'));
    env.take();
    A.playSong(APPLE);
    assert.deepEqual(env.take().map(([op, p]) => [op, p.track.identity]), [['playNow', { catalog: '42' }]]);
  });
});

test('Accounts on a Mac has the row, and Sign in goes out from a real click', () => {
  onMac(() => {
    start();
    assert.equal(card(), '');
    status('signedOut', { click: 7 });
    assert.match(card(), /<button (?![^>]* disabled)[^>]*data-act="accountConnect" data-service="apple"/);
    assert.equal(appleSignIn(false), false);
    assert.equal(appleSignIn(true), true);
    assert.deepEqual(env.take().filter(([op]) => op.startsWith('apple')), [['appleSignIn', { click: 7 }]]);
    assert.match(card(), /Finish signing in in the Apple Music window\./);
  });
});

test('every state and reason says on a Mac what Windows says, about this Mac', () => {
  start();
  let named = 0;
  for (const state of STATES) for (const reason of [undefined, ...REASONS]) {
    status(state, reason ? { reason } : {});
    const windows = card(), mac = onMac(card);
    assert.doesNotMatch(mac, /Windows|\bPC\b/, state + ' ' + reason);
    assert.equal(mac.replaceAll('this Mac', 'this PC'), windows, state + ' ' + reason);
    named += mac.includes('this Mac');
  }
  assert.ok(named >= REASONS.length, 'the sentences that name the computer were among them');
});

test('Apple Music can be picked for a search on a Mac', () => {
  onMac(() => {
    start();
    const pick = id => {
      searchAction('findSource', { getAttribute: () => 'false', setAttribute() {}, focus() {}, getBoundingClientRect: () => ({ left: 0, right: 0, top: 0, bottom: 0 }) });
      env.el('#menu')._onPick(id);
    };
    assert.match(sectionHtml('integrations'), /data-set="appleArtistLook"/);
    status('signedOut', { click: 1 });
    pick('apple');
    assert.equal(searchSource(), 'apple');
    pick('all');
    assert.match(sectionHtml('integrations'), /data-set="appleArtistLook"/);
    for (const [id] of SECTIONS) assert.doesNotMatch(sectionHtml(id), /Windows|LOCALAPPDATA|\bPC\b/, id);
  });
});

test('the line about the output names Apple Music only when it is there, and SoundCloud keeps its own', () => {
  onMac(() => {
    start();
    const note = webFallback => { settings({ audioOutput: { selected: 'usb', devices: [{ id: 'usb', name: 'USB' }], webFallback } }); return outputNote(); };
    const soundcloud = 'SoundCloud plays only on the system default on a Mac.', apple = 'Apple Music cannot use this device and plays on the system default. Another program may be holding it.';
    assert.equal(note(['appleMusic', 'soundcloud']), soundcloud);
    assert.equal(note(['appleMusic']), '');
    status('connected', { storefront: 'us' });
    assert.equal(note(['soundcloud']), soundcloud);
    assert.equal(note(['appleMusic']), apple);
    assert.equal(note(['appleMusic', 'soundcloud']), apple + ' ' + soundcloud);
    assert.equal(note([]), '');
  });
});
