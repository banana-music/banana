// The player's covers by token: bindings and states from the host, covers laid in place without redrawing a row, one report for
// a picture that failed, every matching cover back at once, and the rows past the first 25 asked for while they show.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();

/* ---------- A small page: just enough elements for covers to be laid, scrolled and fail ---------- */
const attr = (html, name) => (new RegExp(' ' + name + '="([^"]*)"').exec(html) || [])[1] ?? null;
class Img {
  constructor(tag) { this.tagName = 'IMG'; this.tag = tag; this.hi = /class="hi/.test(tag); this.classList = { contains: c => c === 'hi' && this.hi, add() {} }; }
  getAttribute(k) { return attr(this.tag, k); }
  closest(sel) { return this.parent && this.parent.closest(sel); }
}
class Cover {
  constructor(html, where) { this.set(html); this.where = where; this.swaps = 0; }
  set(html) { this.data = attr(/^<span[^>]*>/.exec(html)?.[0] || '', 'data-big'); this.childNodes = (html.match(/<img[^>]*>|<svg[^]*?<\/svg>/g) || []).map(t => t.startsWith('<img') ? new Img(t) : { svg: true }); this.adopt(); }
  adopt() { for (const n of this.childNodes) n.parent = this; }
  querySelector() { return this.childNodes.find(n => n.tagName === 'IMG' && !n.hi) || null; }
  getAttribute(k) { return k === 'data-big' ? this.data : null; }
  setAttribute(_k, v) { this.data = v; }
  removeAttribute() { this.data = null; }
  replaceChildren(...nodes) { this.childNodes = nodes; this.adopt(); this.swaps++; }
  closest(sel) { return sel === '.art' ? this : sel.split(', ').includes(this.where) ? this : null; }
  get src() { const i = this.querySelector(); return i ? i.getAttribute('src') : null; }
}
document.createElement = () => ({ set innerHTML(html) { this.content = { firstElementChild: new Cover(html) }; } });

const { onBridge } = await import('../../ui/js/host.js');
const { Lib, S, song } = await import('../../ui/js/state.js');
const { WIRE, cleanArtBindings, cleanArtState } = await import('../../ui/js/logic/appleWire.js');
const { artBroken, artArrived } = await import('../../ui/js/ui/art.js');
const { ART, RELEASE_MS, installArtRegistry, onArtError, onListScroll, patchRows, syncDemand } = await import('../../ui/js/ui/artRegistry.js');
const { menuDrawn } = await import('../../ui/js/ui/menu.js');
const { onPlayerChange, upShown } = await import('../../ui/js/player/nowplaying.js');

const hex = n => n.toString(16).padStart(32, '0');
const T = n => hex(1000 + n), P = n => '/art/' + hex(n) + '.jpg';
let nextId = 0;
const sent = [];
for (const op of ['appleArtDemand', 'appleArtMiss']) window.banana[op] = payload => { sent.push([op, payload]); return ++nextId; };
const takeSent = op => { const all = sent.splice(0); return all.filter(c => c[0] === op).map(c => c[1]); };

const view = (key, id, artUrl) => ({ entry: { id: key, track: { identity: { catalog: String(id) }, title: 'Song ' + id, artist: 'A', durationMs: 1000 } }, availability: { state: 'confirmed' }, ...(artUrl ? { artUrl } : {}) });
const snapshot = (current, up = []) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: 1, current, playing: true, positionMs: 0, picks: up, lane: [], tail: [], shuffle: false, repeat: 'off', canNext: up.length > 0 } });
const art = (n, state = 'ready', path = P(n), extra = {}) => ({ token: T(n), revision: 1, state, ...(state === 'ready' ? { artUrl: path } : {}), ...extra });
const bind = (generation, items, reset = false) => onBridge({ op: 'appleArtBindings', payload: { generation, reset, items: items.map(([entry, a]) => ({ entry, art: a })) } });
const states = (generation, ...items) => onBridge({ op: 'appleArtState', payload: { generation, items } });
const sidOf = id => [...Lib.songs.values()].find(s => s.identity && s.identity.catalog === String(id)).id;
const artOf = id => song(sidOf(id)).art;

/* Draws the panel's big cover and Up next rows as real covers, the way a first full draw left them. */
function screen() {
  const np = env.el('#np');
  const list = { scrollTop: 0, clientHeight: 100, scrollHeight: 1e6, rows: [], classList: { contains: c => c === 'uplist', toggle() {} }, dataset: {} };
  const rowOf = (e, i) => ({ dataset: { song: e.song }, cover: new Cover('<span class="art "><svg></svg></span>', '.uprow'), querySelector(s) { return s === '.art' ? this.cover : null; }, getBoundingClientRect: () => ({ top: i * 60 - list.scrollTop, bottom: i * 60 + 52 - list.scrollTop }) });
  list.rows = S.up.slice(0, upShown.np).map(rowOf);
  list.querySelectorAll = () => list.rows;
  list.getBoundingClientRect = () => ({ top: 0, bottom: 100 });
  list.insertAdjacentHTML = (_w, html) => { const n = (html.match(/class="uprow/g) || []).length, from = list.rows.length; for (let i = 0; i < n; i++) list.rows.push(rowOf(S.up[from + i], from + i)); };
  const big = new Cover('<span class="art bigart"><svg></svg></span>', '#np');
  np.querySelector = s => s.startsWith('.bigart') ? big : s === '.uplist' ? list : null;
  np.querySelectorAll = s => s === '.uprow' ? list.rows : [];
  let draws = 0;
  const html = np.innerHTML;
  Object.defineProperty(np, 'innerHTML', { configurable: true, get: () => html, set: () => { draws++; } });
  const query = document.querySelector;
  document.querySelector = s => s === '#np .uplist' ? list : query(s);
  return { list, big, rows: list.rows, draws: () => draws, close() { document.querySelector = query; Object.defineProperty(np, 'innerHTML', { configurable: true, writable: true, value: html }); np.querySelector = () => null; np.querySelectorAll = () => []; } };
}
const fail = cover => { const img = cover.querySelector(); onArtError({ target: img }); };
function start(current, up) {
  onBridge({ op: 'appleStatus', payload: { state: 'signedOut', click: 1 } });
  onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
  onBridge({ op: 'libraryBegin', payload: {} });
  snapshot(current, up);
  takeSent();
}
const { applyLibrary } = await import('../../ui/js/host.js');
const { cleanLibrary } = await import('../../ui/js/logic/clean.js');
const { localLibrary } = await import('./env.mjs');
applyLibrary(cleanLibrary(localLibrary([{ id: 'al.one', size: 1 }])));

test('the wire: exact shapes, local paths only, bounded', () => {
  assert.equal(WIRE.in.artDemand, 'appleArtDemand');
  assert.equal(WIRE.in.artMiss, 'appleArtMiss');
  const good = { generation: 1, reset: true, items: [{ entry: 5, art: art(1) }] };
  assert.deepEqual(cleanArtBindings(good), { generation: 1, reset: true, items: [{ entry: 5, art: { token: T(1), revision: 1, state: 'ready', path: P(1), retryMs: 0 } }] });
  for (const bad of [art(1, 'ready', 'https://is1-ssl.mzstatic.com/x.jpg'), art(1, 'ready', '/art/../x.jpg'), { ...art(1), token: 'x' }, { ...art(1), state: 'new' }, { ...art(1), revision: -1 }, null]) {
    assert.deepEqual(cleanArtState({ generation: 1, items: [bad] }).items, []);
  }
  assert.equal(cleanArtState({ generation: 1, items: Array(65).fill(art(1)) }), null);
  assert.equal(cleanArtState({ items: [] }), null);
  // A path that comes with a state that holds nothing is not kept.
  assert.equal(cleanArtState({ generation: 1, items: [{ ...art(1), state: 'requested' }] }).items[0].path, undefined);
});

test('covers come to Up next and the playing song without redrawing the panel, in either order of arrival', () => {
  start(view(1, 101), [view(2, 102), view(3, 103), view(4, 102)]);
  const page = screen();
  try {
    bind(1, [[1, art(1, 'requested')], [2, art(2, 'requested')], [3, art(3)], [4, art(2, 'requested')]]);
    assert.equal(page.rows[1].cover.src, P(3));
    assert.equal(page.rows[0].cover.src, null, 'still on its way: the drawn disc stays');
    states(1, art(1), art(2));
    assert.equal(page.big.src, P(1));
    assert.deepEqual(page.rows.map(r => r.cover.src), [P(2), P(3), P(2)], 'the same song twice gets its cover twice');
    assert.equal(page.rows[1].cover.swaps, 1, 'a cover that did not change is left alone');
    assert.equal(page.draws(), 0, 'no row, button or scroll position was replaced');
    // The next song plays: its cover is there at once, and bindings that came before their snapshot wait for it.
    bind(1, [[5, art(5)]]);
    snapshot(view(2, 102), [view(3, 103), view(4, 102), view(5, 105)]);
    assert.equal(artOf(102), P(2));
    assert.equal(artOf(105), P(5));
    assert.equal(song(sidOf(101)).boundArt, undefined, 'a song that left the queue gives its cover back');
  } finally { page.close(); }
});

test('one failed picture is reported once, falls back everywhere at once and comes back everywhere', () => {
  start(view(1, 201), [view(2, 202), view(3, 203)]);
  const page = screen();
  try {
    // One album: three songs share one picture.
    bind(1, [[1, art(21, 'ready', P(20))], [2, art(22, 'ready', P(20))], [3, art(23, 'ready', P(20))]]);
    assert.ok([page.big, ...page.rows.map(r => r.cover)].every(c => c.src === P(20)));
    const before = page.rows.map(r => r.cover);
    fail(page.rows[0].cover.childNodes[0] && page.rows[0].cover);
    assert.deepEqual(takeSent('appleArtMiss'), [{ generation: 1, token: T(21), revision: 1, art_url: P(20) }]);
    assert.ok([page.big, ...before].every(c => c.src === null), 'no broken picture stays anywhere');
    // The others failed as well and say so late: nothing more is sent or drawn.
    const swaps = before.map(c => c.swaps);
    onArtError({ target: Object.assign(new Img('<img src="' + P(20) + '">'), { parent: before[1] }) });
    assert.deepEqual(takeSent('appleArtMiss'), []);
    assert.deepEqual(before.map(c => c.swaps), swaps);
    states(1, art(21, 'ready', P(29)), art(22, 'ready', P(29)), art(23, 'ready', P(29)));
    assert.ok([page.big, ...before].every(c => c.src === P(29)));
    assert.equal(page.draws(), 0);
    // The host still holds the very same picture: it is tried once more, reported once more, and then given up.
    fail(before[0]);
    states(1, art(21, 'ready', P(29)), art(22, 'ready', P(29)), art(23, 'ready', P(29)));
    assert.equal(artBroken(P(29)), false);
    assert.equal(before[0].src, P(29));
    fail(before[0]);
    assert.equal(takeSent('appleArtMiss').length, 2);
    states(1, art(21, 'rejected'), art(22, 'rejected'), art(23, 'rejected'));
    assert.ok(before.every(c => c.src === null));
    assert.deepEqual(takeSent('appleArtMiss'), []);
  } finally { page.close(); artArrived(P(20)); artArrived(P(29)); }
});

test('a dead path of the playing entry gives way to the cover the host holds for its place in the queue', () => {
  start(view(1, 301, P(31)), []);
  const page = screen();
  try {
    bind(1, [[1, art(30)]]);
    assert.equal(page.big.src === null || page.big.src === P(31), true);
    assert.equal(artOf(301), P(31), 'the playing entry names its own picture first');
    onPlayerChange();
    page.big.set('<span class="art bigart" data-big="' + P(31) + '"><img alt="" src="' + P(31) + '" data-tint-src></span>');
    fail(page.big);
    assert.equal(artOf(301), P(30));
    assert.equal(page.big.src, P(30));
    assert.deepEqual(takeSent('appleArtMiss'), [], 'that path was never given with a token');
  } finally { page.close(); artArrived(P(31)); }
});

test('clones, large layers and pictures that are not covers are left alone, and a cover that fails in a list goes everywhere', () => {
  start(view(1, 401), []);
  const page = screen();
  try {
    bind(1, [[1, art(40)]]);
    const img = (where, src = P(40), tag = '') => { const c = new Cover('<span class="art "><img src="' + src + '"' + tag + '></span>', where); return c.childNodes[0]; };
    onArtError({ target: img('.song-ghost') });
    onArtError({ target: img('.coverfly') });
    onArtError({ target: img('#np', P(40), ' class="hi in"') });
    onArtError({ target: img('#np', '/img/logo.png') });
    onArtError({ target: { tagName: 'SCRIPT' } });
    onArtError(null);
    assert.deepEqual(takeSent('appleArtMiss'), []);
    assert.equal(artBroken(P(40)), false);
    // The page's own list failed to show it: the host hears it once, and no other place keeps the picture that is gone.
    onArtError({ target: img('#view') });
    assert.equal(takeSent('appleArtMiss').length, 1);
    assert.equal(artBroken(P(40)), true);
    assert.equal(page.big.src, null);
    states(1, art(40, 'ready', P(41)));
    assert.equal(page.big.src, P(41));
  } finally { page.close(); artArrived(P(40)); }
});

test('an account change or a sign-out takes every cover away and an old answer brings none back', () => {
  start(view(1, 501), [view(2, 502)]);
  bind(1, [[1, art(51)], [2, art(52)]]);
  assert.equal(artOf(501), P(51));
  bind(2, [], true);
  assert.equal(artOf(501), undefined);
  states(1, art(51));
  assert.equal(artOf(501), undefined);
  bind(2, [[1, art(53)]]);
  assert.equal(artOf(501), P(53));
  onBridge({ op: 'appleStatus', payload: { state: 'signedOut', click: 2 } });
  assert.equal(artOf(501), undefined);
  assert.equal(ART.tokens.size + ART.entries.size + ART.held.size, 0);
});

test('rows past the first 25 appear near the end, are asked for while they show and released afterwards', () => {
  const up = Array.from({ length: 70 }, (_, i) => view(i + 2, 600 + i));
  start(view(1, 599), up);
  const page = screen();
  try {
    const all = up.map((v, i) => [v.entry.id, art(600 + i, i < 25 ? 'ready' : 'registered')]);
    bind(1, all.slice(0, 64)); bind(1, all.slice(64));
    syncDemand(0);
    assert.deepEqual(takeSent('appleArtDemand'), [], 'the host keeps the first 25 by itself');
    assert.equal(page.rows.length, 25);
    // Scrolled near the end: 25 more rows, added below. Nothing that is there is drawn again.
    const first = page.rows[0];
    page.list.scrollHeight = 25 * 60; page.list.scrollTop = 24 * 60;
    onListScroll({ target: page.list });
    assert.equal(page.rows.length, 50);
    assert.equal(page.rows[0], first);
    assert.equal(upShown.np, 50);
    syncDemand(0);
    const [ask] = takeSent('appleArtDemand');
    assert.equal(ask.generation, 1);
    assert.deepEqual(ask.add.map(w => [w.token, w.visibility]), [[T(625), 'visible'], [T(626), 'near'], [T(627), 'near']]);
    assert.ok(ask.add.every(w => w.revision === 1));
    syncDemand(1);
    assert.deepEqual(takeSent('appleArtDemand'), [], 'asked once');
    states(1, art(625));
    assert.equal(page.rows[25].cover.src, P(625));
    assert.equal(page.draws(), 0);
    // Back at the top: kept for a moment, then released in one message with a newer count.
    page.list.scrollTop = 0;
    syncDemand(1000);
    assert.deepEqual(takeSent('appleArtDemand'), []);
    syncDemand(1000 + RELEASE_MS);
    const [off] = takeSent('appleArtDemand');
    assert.deepEqual([off.add, off.remove.sort()], [[], [T(625), T(626), T(627)]]);
    assert.ok(off.sequence > ask.sequence && off.subscription === ask.subscription);
    assert.equal(ART.asked.size, 0);
    // The host had no room for a row that still shows: it is asked for again.
    page.list.scrollTop = 24 * 60;
    syncDemand(9000);
    takeSent();
    states(1, { token: T(625), revision: 0, state: 'deferred', retryMs: 2000 });
    syncDemand(12000);
    assert.deepEqual(takeSent('appleArtDemand')[0].add.map(w => w.token), [T(625)]);
    assert.equal(page.rows[25].cover.src, P(625), 'a refusal takes no cover away');
  } finally { page.close(); snapshot(null, []); }
});

test('rows that are not the queue as it is now are drawn again, never patched with the wrong cover', () => {
  start(view(1, 701), [view(2, 702)]);
  const page = screen();
  try {
    page.rows[0].dataset.song = 'other';
    assert.equal(patchRows(env.el('#np')), false);
    bind(1, [[2, art(72)]]);
    assert.equal(page.draws(), 1);
  } finally { page.close(); }
});

test('a cover in the open menu is asked for, and laid there when it comes', () => {
  start(view(1, 700), []);
  bind(9, [], true);
  ART.tokens.set(T(90), { token: T(90), revision: 1, state: 'pending' });
  ART.spots.set(T(90), []);
  const cover = { ...new Cover('<span class="art "><svg></svg></span>', '#menu'), getAttribute: k => k === 'data-art' ? T(90) : null, getBoundingClientRect: () => ({ top: 20, bottom: 44, left: 20, right: 44 }) };
  const menu = env.el('#menu'), all = document.querySelectorAll, height = globalThis.innerHeight;
  globalThis.innerHeight = 800;
  menu.getBoundingClientRect = () => ({ top: 10, bottom: 300, left: 10, right: 250, width: 240, height: 290 });
  menu.querySelectorAll = sel => sel === '.art[data-art]' ? [cover] : [];
  let laid = '';
  document.querySelectorAll = sel => { if (sel.includes('#menu .art[data-art]')) laid = sel; return all(sel); };
  try {
    takeSent();
    syncDemand();
    assert.deepEqual(takeSent('appleArtDemand').flatMap(p => p.add).filter(a => a.token === T(90)), [{ token: T(90), revision: 1, visibility: 'visible' }]);
    states(9, art(90));
    assert.ok(laid, 'the menu is among the places a cover is laid');
    installArtRegistry({ addEventListener() {} });
    assert.equal(menuDrawn.size, 1, 'a list that is drawn asks again');
  } finally { document.querySelectorAll = all; menu.querySelectorAll = () => []; globalThis.innerHeight = height; }
});
