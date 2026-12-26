// A cover's colour comes from its picture, and reading it decodes the whole picture on the page's own thread. So only a cover
// whose colour is asked for is read, and the accent, a page's tint and the Top picks still get theirs as early as they can.
import {beforeEach, test} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv, localId, localLibrary} from './env.mjs';

const env = installEnv();
const vars = new Map();
document.documentElement.style = {setProperty: (k, v) => vars.set(k, v), removeProperty: k => vars.delete(k)};
// In the light theme the mark of the playing row is filled with the accent.
globalThis.getComputedStyle = () => ({paddingLeft: '40px', fill: vars.get('--accent-text') ?? 'banana'});
globalThis.devicePixelRatio = 1;
let frame = null, laidOut = null;
globalThis.requestAnimationFrame = f => { frame = f; return 1; };
globalThis.ResizeObserver = class { constructor(f) { this.f = f; } observe(target) { laidOut = () => this.f([{target, contentRect: {width: 24, height: 17}}]); } unobserve() {} disconnect() {} };

/* ---------- The pictures the page's HTML names ----------
   `there` holds the ones that have loaded. A row's picture (loading="lazy") only loads near the window, which `near` holds. */
const there = new Set(), near = new Set(), failed = new Set(), read = [], pictures = new Map();
const art = n => '/art/' + n.toString(16).padStart(32, '0') + '.jpg';
const colour = url => [parseInt(url.slice(-6, -4), 16), 40, 200];
class Picture {
 constructor(tag, before) { this.tagName = 'IMG'; this.tag = tag; this.before = before; this.listeners = []; this.classList = {contains: () => false}; }
 getAttribute(k) { return new RegExp(' ' + k + '="([^"]*)"').exec(this.tag)?.[1] ?? null; }
 get src() { return this.getAttribute('src'); }
 get loading() { return this.getAttribute('loading') || 'eager'; }
 get complete() { return failed.has(this.src) || (this.loading === 'lazy' ? near : there).has(this.src); }
 get naturalWidth() { return this.complete && !failed.has(this.src) ? 600 : 0; }
 addEventListener(type, f) { if (type === 'load' && !this.listeners.includes(f)) this.listeners.push(f); }
 closest(sel) { return sel.includes('.colhead') && /<div class="(?:colhead"><span class="art cover|arthead"><span class="art avatar)[^>]*>$/.test(this.before) ? {} : null; }
}
const drawn = part => {
 const html = env.el(part).innerHTML || env.el(part).outerHTML;
 return [...html.matchAll(/<img [^>]*>/g)].map(m => {
  const key = part + m.index + m[0];
  if (!pictures.has(key)) pictures.set(key, new Picture(m[0], html.slice(0, m.index)));
  return pictures.get(key);
 });
};
const everywhere = () => ['#view', '#barNow', '#np', '#sideCover'].flatMap(drawn);
const pick = (all, sel) => { const url = /^img\[src="([^"]+)"\]$/.exec(sel)?.[1]; return url ? all.filter(x => x.src === url) : sel === 'img[data-tint-src]' ? all.filter(x => x.tag.includes(' data-tint-src')) : []; };
const marks = [], filled = [];
document.querySelectorAll = sel => sel === '.bn-np' ? marks : pick(everywhere(), sel);
env.el('#view').querySelectorAll = sel => pick(drawn('#view'), sel);
const element = document.createElement;
document.createElement = tag => tag !== 'canvas' ? element(tag) : {remove() {}, getContext: () => {
 let of = null;
 return {setTransform() {}, clearRect() {}, beginPath() {}, roundRect() {}, fill() { filled.push(this.fillStyle); }, drawImage(img) { assert.ok(img.naturalWidth, 'a picture that is not there has no colour'); of = colour(img.src); read.push(img.src); }, getImageData: () => ({data: Uint8ClampedArray.from({length: 24 * 24 * 4}, (_, i) => i % 4 === 3 ? 255 : of[i % 4])})};
}};
function arrive(url) {
 there.add(url);
 for (const x of everywhere()) if (x.src === url && x.loading !== 'lazy') for (const f of x.listeners.splice(0)) f({target: x});
}

const {applySettings} = await import('../../ui/js/appearance.js');
const {onPlayerChange} = await import('../../ui/js/player/nowplaying.js');
const {setRoute} = await import('../../ui/js/router.js');
const {DEFAULT_SETTINGS, S, loadLibrary, store} = await import('../../ui/js/state.js');
const {tintCache} = await import('../../ui/js/ui/art.js');
const {renderView, watchCover} = await import('../../ui/js/views/index.js');

// Ninety albums of two songs, each with a cover of its own, and a list with one song of each.
const MIX = 'pl.' + 'a'.repeat(32), songOf = n => localId(n * 2 - 1);
const lib = localLibrary(Array.from({length: 90}, (_, i) => ({id: 'al.' + (i + 1), size: 2, title: 'Album ' + (i + 1)})));
lib.albums.forEach((a, i) => { a.art = art(i + 1); });
lib.playlists.push({id: MIX, title: 'Mix', songIds: lib.albums.map(a => a.songIds[0])});
loadLibrary(lib);
const go = route => { setRoute(route); renderView(); };
const tint = () => /rgba\((\d+),/.exec(env.el('#tint').style.background)?.[1] ?? null;
const accent = () => vars.get('--accent') ?? 'banana';
let key = 0;
const play = n => { S.cur = {key: ++key, song: songOf(n)}; onPlayerChange(); };

beforeEach(() => {
 for (const x of [there, near, failed, pictures, tintCache, vars]) x.clear();
 S.cur = null; S.up = [];
 Object.assign(store.settings, DEFAULT_SETTINGS);
 go({name: 'home'}); onPlayerChange(); applySettings();
 read.length = 0;
});

test('the accent follows the cover of a song whose row never came near the window', () => {
 store.settings.accent = 'art';
 go({name: 'playlist', id: MIX});
 play(80);
 assert.equal(accent(), 'banana');
 arrive(art(80));
 const first = accent();
 assert.match(first, /^rgb\(/);
 assert.deepEqual(read, [art(80)]);
 // The next song's cover is still loading: the accent goes from one cover's colour straight to the next one's.
 play(81);
 assert.equal(accent(), first);
 arrive(art(81));
 assert.match(accent(), /^rgb\(/);
 assert.notEqual(accent(), first);
 // One that is loaded already gives its colour with the song, one that cannot be loaded gives Banana's own back.
 play(80);
 assert.equal(accent(), first);
 play(82);
 failed.add(art(82)); onPlayerChange();
 assert.equal(accent(), 'banana');
 assert.deepEqual(read, [art(80), art(81)], 'each cover is read once');
});

test('the accent waits for the big cover in the sidebar too, and only when it is From album art', () => {
 play(20); arrive(art(20));
 assert.deepEqual([accent(), read.length], ['banana', 0]);
 store.settings.accent = 'art'; store.coverInSidebar = true;
 try {
  play(21);
  assert.equal(accent(), 'banana');
  arrive(art(21));
  assert.match(accent(), /^rgb\(/);
 } finally { store.coverInSidebar = false; }
});

test('the mark of the playing row changes its colour with the accent, also when that waited for the cover', () => {
 const has = new Set(['bn-np', 'bn-np--s']);
 const mark = {isConnected: true, classList: {contains: c => has.has(c), add: c => has.add(c), remove: c => has.delete(c), toggle: (c, on) => on ? has.add(c) : has.delete(c)},
  querySelector: sel => sel === 'svg' ? {getAttribute: () => '8 14 104 76'} : {}, closest: sel => sel === 'tr[data-song]' ? {classList: {contains: () => true}} : null, append(canvas) { canvas.parentNode = mark; }};
 const drawnIn = () => { frame(performance.now()); return filled.at(-1); };
 marks.push(mark); store.settings.accent = 'art'; S.playing = true;
 try {
  play(80); laidOut();
  assert.equal(drawnIn(), 'banana');
  arrive(art(80));
  assert.match(vars.get('--accent-text'), /^rgb\(/);
  assert.equal(drawnIn(), vars.get('--accent-text'));
 } finally { mark.isConnected = false; marks.length = 0; S.playing = false; onPlayerChange(); }
});

test('a long list reads no cover, and an album opened from it has its colour on the first draw', () => {
 for (let n = 1; n <= 20; n++) near.add(art(n));
 go({name: 'playlist', id: MIX});
 assert.deepEqual(read, []);
 go({name: 'album', id: 'al.7'});
 assert.equal(tint(), '7');
 assert.deepEqual(read, [art(7)]);
});

test('an album whose cover was nowhere takes its colour as that cover loads, and at once from then on', () => {
 go({name: 'album', id: 'al.33'});
 assert.equal(tint(), null);
 arrive(art(33));
 assert.equal(tint(), '33');
 go({name: 'album', id: 'al.34'});
 assert.equal(tint(), null, 'never the colour of the page before');
 there.clear();
 go({name: 'album', id: 'al.33'});
 assert.equal(tint(), '33');
 assert.deepEqual(read, [art(33)]);
});

test('a Top pick is still read as it loads, for the shade of its words', () => {
 const pale = [], card = {classList: {toggle: (c, on) => pale.push([c, on])}};
 const loaded = new Picture('<img src="' + art(255) + '" data-tint-src>', '');
 there.add(art(255));
 loaded.closest = sel => sel === '.pickart > .art' ? {closest: () => card} : null;
 watchCover(loaded);
 assert.deepEqual([read, pale], [[art(255)], [['pale', false]]]);
});

test('a search reads only the cover of its top result', () => {
 for (let n = 1; n <= 90; n++) { near.add(art(n)); there.add(art(n)); }
 go({name: 'search', q: 'Album 7'});
 assert.match(env.el('#view').innerHTML, /findTop album/);
 assert.ok(drawn('#view').length > 1, 'other covers are on the page');
 renderView({keepFocus: true});
 assert.deepEqual(read, [art(7)]);
});
