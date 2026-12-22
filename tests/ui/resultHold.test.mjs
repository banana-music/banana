// New search results wait out of sight for their covers (views/resultHold.js): what ends the wait, what never starts one, and
// what the page on screen keeps meanwhile.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();

/* ---------- Just enough elements to lay results out: rows 100 px high, each with one cover ---------- */
class Row {
  constructor(html, i) {
    this.html = html; this.i = i;
    this.dataset = { song: /data-song="([^"]*)"/.exec(html)?.[1], scRef: /data-sc-ref="([^"]*)"/.exec(html)?.[1] };
    const src = /<img src="([^"]*)"/.exec(html)?.[1], token = /data-art="([^"]*)"/.exec(html)?.[1] ?? null;
    this.img = src ? { complete: false } : null;
    this.art = { querySelector: () => this.img, getAttribute: () => token };
  }
  querySelectorAll() { return [this.art]; }
  querySelector(sel) { return sel === '[data-ai]' && this.html.includes('data-ai=') ? {} : null; }
  getBoundingClientRect() { return { top: this.i * 100, bottom: this.i * 100 + 90 }; }
}
class Page {
  constructor() { this.childNodes = []; }
  set innerHTML(html) { this.childNodes = [...html.matchAll(/<div class="findRow"[^]*?<\/div>/g)].map((m, i) => new Row(m[0], i)); }
  replaceChildren(...nodes) { this.childNodes = nodes; }
  querySelectorAll(sel) {
    if (sel === '.art img') return this.childNodes.filter(r => r.img);
    return sel.startsWith('.findRow') ? this.childNodes : [];
  }
  querySelector(sel) { return sel === '.art[data-art]' ? this.childNodes.find(r => r.html.includes('data-art=')) || null : null; }
  getBoundingClientRect() { return { top: 0, bottom: this.childNodes.length * 100, left: 0, right: 500, width: 500 }; }
}
const stagePage = new Page(), stagePop = new Page();
document.createElement = () => ({ setAttribute() {}, addEventListener() {}, firstElementChild: stagePage, lastElementChild: stagePop, isConnected: true });
const view = Object.assign(env.el('#view'), { offsetTop: 0 }), screen = new Page();
view.replaceChildren = (...nodes) => screen.replaceChildren(...nodes);
view.querySelectorAll = sel => screen.querySelectorAll(sel);
view.querySelector = () => null;
Object.assign(env.el('#main'), { scrollTop: 0, clientHeight: 400, appendChild() {} });

const { holdResults, dropHold, holding, pageRefs, HOLD_MS, QUIET_MS, GAP_MS } = await import('../../ui/js/views/resultHold.js');
const { setRoute } = await import('../../ui/js/router.js');
const { ctxs } = await import('../../ui/js/views/shared.js');
const { Lib } = await import('../../ui/js/state.js');
const { goneArt, tokenArt } = await import('../../ui/js/ui/art.js');

const T = n => String(n).padStart(32, '0');
const row = (id, cover = '') => '<div class="findRow" data-song="' + id + '"><span class="art"' + (cover.startsWith('t') ? ' data-art="' + T(cover.slice(1)) + '"' : '') + '>' + (cover === 'img' ? '<img src="/art/' + id + '">' : '') + '</span></div>';
const rows = list => list.map(([id, cover]) => row(id, cover)).join('');

let clock = 0;
/* Runs one case with its own clock. `search` draws results for a text as renderView does. */
function wait(t, run) {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  t.mock.method(performance, 'now', () => clock);
  screen.replaceChildren(); dropHold(); ctxs.clear(); goneArt.clear(); tokenArt.clear();
  const shown = [], quiet = [];
  const pass = ms => { for (let i = 0; i < ms; i += 10) { clock += 10; t.mock.timers.tick(10); } };
  const search = (q, list, ctx = q) => {
    setRoute({ name: 'search', q });
    const before = pageRefs();
    ctxs.clear(); ctxs.set('search', ctx);
    const show = nodes => { screen.replaceChildren(...nodes); shown.push(nodes.map(n => n.dataset.song)); };
    const ready = holdResults(rows(list), before, show, html => quiet.push(html));
    if (Array.isArray(ready)) show(ready);
    return ready;
  };
  try { run({ search, pass, shown, quiet, load: (...ids) => { for (const r of stagePage.childNodes) if (ids.includes(r.dataset.song)) r.img.complete = true; } }); } finally { dropHold(); }
}

test('results show together once the covers in sight have loaded, whatever is below them', t => wait(t, ({ search, pass, shown, load, quiet }) => {
  assert.equal(search('a', [['s1', 'img'], ['s2', 'img'], ['s3', 'img'], ['s4', 'img'], ['s5', 'img'], ['s6', 'img']]), true);
  assert.match(quiet[0], /Results for “a”[^]*role="status">Searching…/, 'an empty page says it is searching');
  load('s1', 's2', 's3'); pass(100);
  assert.deepEqual(shown, []);
  load('s4'); pass(40);
  assert.deepEqual(shown, [['s1', 's2', 's3', 's4', 's5', 's6']], 'the fifth and sixth are under the fold');
  assert.equal(holding(), false);
}));

test('a wait ends at the limit, and another answer to the same text does not make it longer', t => wait(t, ({ search, pass, shown }) => {
  search('a', [['s1', 'img']]);
  pass(HOLD_MS - 100);
  search('a', [['s1', 'img'], ['s2', 'img']]);
  assert.deepEqual(shown, []);
  pass(130);
  assert.deepEqual(shown, [['s1', 's2']]);
}));

test('typing on drops the wait for the old text and starts its own', t => wait(t, ({ search, pass, shown }) => {
  search('a', [['s1', 'img']]);
  pass(HOLD_MS - 100);
  search('ab', [['s2', 'img']]);
  pass(200);
  assert.deepEqual(shown, []);
  pass(HOLD_MS - 170);
  assert.deepEqual(shown, [['s2']]);
}));

test('a cover that is gone or failed keeps nothing back, one on its way does', t => wait(t, ({ search, pass, shown }) => {
  goneArt.add(T(1)); tokenArt.set(T(2), '/art/broken.jpg');
  assert.ok(Array.isArray(search('a', [['s1', 't1'], ['s2', 't2']])));
  assert.equal(shown.length, 1);
  assert.equal(search('b', [['s3', 't3']]), true);
  goneArt.add(T(3)); pass(40);
  assert.deepEqual(shown[1], ['s3']);
}));

test('a song with no word of a cover is waited for only while covers come in; a local one never', t => wait(t, ({ search, pass, shown, load }) => {
  for (const id of ['p1', 'p2']) Lib.songs.set(id, { id, transient: true, providerSearch: true });
  Lib.songs.set('l1', { id: 'l1' });
  try {
    assert.ok(Array.isArray(search('a', [['l1', '']])));
    search('b', [['p1', '']]);
    pass(QUIET_MS - 50); assert.equal(shown.length, 1);
    pass(90); assert.deepEqual(shown[1], ['p1']);
    search('c', [['p2', ''], ['s1', 'img']]);
    pass(30); load('s1'); pass(GAP_MS - 50); assert.equal(shown.length, 2);
    pass(90); assert.deepEqual(shown[2], ['p2', 's1']);
  } finally { for (const id of ['p1', 'p2', 'l1']) Lib.songs.delete(id); }
}));

test('results on screen stay and keep what they act on until the new ones replace them', t => wait(t, ({ search, pass, shown, load, quiet }) => {
  search('a', [['s1', 't9']], 'old'); pass(HOLD_MS + 30);
  assert.deepEqual(shown, [['s1']]);
  // Its missing cover holds nothing back on a redraw.
  assert.ok(Array.isArray(search('a', [['s1', 't9']], 'old')));
  quiet.length = 0;
  search('ab', [['s1', 't9'], ['s2', 'img']], 'new');
  assert.equal(ctxs.get('search'), 'old');
  assert.deepEqual(screen.childNodes.map(r => r.dataset.song), ['s1']);
  assert.deepEqual(quiet, []);
  load('s2'); pass(40);
  assert.equal(ctxs.get('search'), 'new');
  assert.deepEqual(screen.childNodes.map(r => r.dataset.song), ['s1', 's2']);
}));

test('a page without results is never held', t => wait(t, ({ search, pass, shown }) => {
  search('a', [['s1', 'img']]);
  assert.equal(search('ab', []), null);
  pass(HOLD_MS + 50);
  assert.deepEqual(shown, []);
}));

test('an Apple song keeps playing from its row until the row goes, and goes with the account at once', async () => {
  const { AB, purgeSongs, purgeLeftSongs } = await import('../../ui/js/browse/collections.js');
  const add = () => { for (const id of ['on', 'off']) { Lib.songs.set(id, { id, apple: true, transient: true, identity: { catalog: id } }); AB.songs.add(id); } };
  const all = document.querySelectorAll;
  let drawn = ['on'];
  document.querySelectorAll = () => drawn.map(id => ({ dataset: { song: id } }));
  try {
    add(); purgeSongs(new Set(['on', 'off']));
    assert.deepEqual([Lib.songs.has('on'), Lib.songs.has('off')], [true, false]);
    purgeLeftSongs(); assert.equal(Lib.songs.has('on'), true, 'still drawn');
    drawn = []; purgeLeftSongs(); assert.equal(Lib.songs.has('on'), false);
    drawn = ['on']; add(); purgeSongs();
    assert.equal(Lib.songs.has('on'), false);
  } finally { document.querySelectorAll = all; purgeLeftSongs(); }
});
