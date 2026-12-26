// The mark that bounces while a song plays (ui/js/ui/playingMark.js): the design's bars, drawn on a canvas over the still svg.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900; globalThis.devicePixelRatio = 1.25;
let frame = null;
globalThis.requestAnimationFrame = f => { frame = f; return 1; };
globalThis.cancelAnimationFrame = () => { frame = null; };
/* The browser tells the size of a canvas in the screen's own pixels. */
const watched = new Map();
let tell = null;
globalThis.ResizeObserverEntry = class { get devicePixelContentBoxSize() { return null; } };
globalThis.ResizeObserver = class { constructor(f) { this.f = f; } observe(el, how) { watched.set(el, how); tell = (size, target = el) => this.f([{target, contentRect: {}, devicePixelContentBoxSize: [{inlineSize: size[0], blockSize: size[1]}]}]); } unobserve(el) { watched.delete(el); } disconnect() {} };
const {applyMotion} = await import('../../ui/js/motion.js');
const {store} = await import('../../ui/js/state.js');
const {ICE} = await import('../../ui/js/christmas.js');
const {NP_CUTS} = await import('../../ui/js/ui/icons.js');
const {HEIGHTS, heightAt, syncMarks} = await import('../../ui/js/ui/playingMark.js');

/* A canvas that writes down the bars drawn on it since it was last cleared. */
function canvas() {
 const c = {width: 0, height: 0, bars: [], parentNode: null, fit: null, remove() { this.parentNode.canvas = null; this.parentNode = null; }};
 const pen = {setTransform(...m) { c.fit = m; }, clearRect() { c.bars = []; }, beginPath() { this.path = []; }, roundRect(...bar) { this.path.push(bar); },
  fill() { for (const bar of this.path) c.bars.push({bar, colour: this.fillStyle}); }, createLinearGradient: (...line) => ({line, stops: [], addColorStop(...s) { this.stops.push(s); }})};
 return Object.assign(c, {getContext: () => pen});
}
document.createElement = () => canvas();
let fill = 'rgb(255, 210, 63)';
globalThis.getComputedStyle = () => ({fill});
function mark(cut, ...classes) {
 const has = new Set(['bn-np', 'bn-np--' + cut, 'is-playing', ...classes]);
 return {has, canvas: null, isConnected: true, covered: false, classList: {contains: c => has.has(c), add: c => has.add(c), remove: c => has.delete(c)},
  querySelector(s) { return s === 'svg' ? {getAttribute: () => NP_CUTS[cut].viewBox} : s === 'svg g' ? {} : null; },
  closest(s) { return s.split(',').includes('[inert]') && this.covered ? this : null; }, append(c) { c.parentNode = this; this.canvas = c; }};
}
let page = [];
document.querySelectorAll = s => s === '.bn-np' ? page : [];
const near = (a, b, why) => assert.ok(Math.abs(a - b) < 1e-9, why + ': ' + a + ', not ' + b);
test.afterEach(() => { page.forEach(m => { m.has.delete('is-playing'); }); syncMarks(); page = []; document.documentElement.classList.remove('christmas'); });

test('the bars are the design\'s: every height at its moment, an even pace in between, around the still bar\'s middle', () => {
 for (const cut of ['s', 'm']) {
  assert.equal(HEIGHTS[cut].length, NP_CUTS[cut].bars.length);
  for (const heights of HEIGHTS[cut]) assert.equal(heights.length, 24);
 }
 near(heightAt(HEIGHTS.m[0], 0), 14.8, 'the first moment');
 near(heightAt(HEIGHTS.m[0], 1600 / 24), 17.6, 'the second');
 near(heightAt(HEIGHTS.m[0], 1600 / 48), 16.2, 'halfway');
 near(heightAt(HEIGHTS.m[0], 1600 - 1600 / 48), (11.9 + 14.8) / 2, 'the end runs into the start');
 near(heightAt(HEIGHTS.s[4], 16000), 18.6, 'ten loops on');
 const logo = mark('m', 'brand-mark');
 page = [logo]; syncMarks(); tell([43, 28]);
 frame(400);
 assert.equal(logo.canvas.bars.length, 7);
 logo.canvas.bars.forEach(({bar: [x, y, w, h, r], colour}, i) => {
  const [left, top, wide, tall] = NP_CUTS.m.bars[i];
  assert.deepEqual([x, w, r, colour], [left, wide, wide / 2, fill]);
  near(h, HEIGHTS.m[i][6], 'the height of bar ' + i + ' a quarter in');
  near(y + h / 2, top + tall / 2, 'the middle of bar ' + i);
 });
 frame(500);
 near(logo.canvas.bars[0].bar[3], heightAt(HEIGHTS.m[0], 500), 'the next turn');
});

test('the canvas has the screen\'s own pixels and fits its picture as the svg does', () => {
 const row = mark('s');
 page = [row]; syncMarks();
 assert.deepEqual(watched.get(row.canvas), {box: 'device-pixel-content-box'});
 tell([30, 22]);
 assert.deepEqual([row.canvas.width, row.canvas.height], [30, 22]);
 const [vx, vy, vw, vh] = NP_CUTS.s.viewBox.split(' ').map(Number), scale = Math.min(30 / vw, 22 / vh);
 assert.deepEqual(row.canvas.fit, [scale, 0, 0, scale, (30 - vw * scale) / 2 - vx * scale, (22 - vh * scale) / 2 - vy * scale]);
});

test('a mark that is not laid out draws nothing, and moves again once it is', () => {
 const row = mark('s');
 page = [row]; syncMarks(); tell([30, 22]);
 frame(0);
 // The pointer is over the row: its play button takes the mark's place.
 tell([0, 0]);
 const drawn = row.canvas.bars; frame(40);
 assert.equal(row.canvas.bars, drawn);
 assert.ok(row.has.has('is-moving'));
 tell([30, 22]);
 frame(80);
 near(row.canvas.bars[0].bar[3], heightAt(HEIGHTS.s[0], 80), 'the first bar');
});

test('the still mark is back when the song pauses, with less motion, and under the full screen view', () => {
 const logo = mark('m', 'brand-mark'), row = mark('s');
 page = [logo, row]; syncMarks();
 const moving = () => page.map(m => !!m.canvas && m.has.has('is-moving'));
 assert.deepEqual(moving(), [true, true]);
 logo.covered = row.covered = true; syncMarks();
 assert.deepEqual(moving(), [false, false]);
 assert.equal(watched.size, 0);
 logo.covered = row.covered = false; syncMarks();
 assert.deepEqual(moving(), [true, true]);
 store.settings.reduceMotion = true; applyMotion();
 assert.deepEqual(moving(), [false, false], 'at once');
 store.settings.reduceMotion = false; applyMotion();
 assert.deepEqual(moving(), [true, true], 'and back');
 logo.has.delete('is-playing'); row.has.delete('is-playing'); syncMarks();
 assert.deepEqual(moving(), [false, false]);
});

test('the logo\'s mark rests while the GTA logo stands in its place, and bounces again as that one leaves', async t => {
 const player = await import('../../ui/js/player/nowplaying.js');
 const {Lib, S} = await import('../../ui/js/state.js');
 t.mock.timers.enable({apis: ['setTimeout', 'setInterval']});
 let changed = null;
 globalThis.MutationObserver = class { constructor(f) { changed = f; } observe(el, how) { assert.deepEqual([el, how.attributeFilter], [brand, ['data-gta']]); } disconnect() {} };
 const brand = Object.assign(env.el('.bn-brand'), {querySelector: () => ({classList: {toggle() {}, remove() {}}, decode: async () => {}})});
 const logo = mark('m', 'brand-mark'), row = mark('s');
 logo.closest = s => s.split(',').includes('[data-gta="' + brand.dataset.gta + '"]') ? brand : null;
 row.closest = s => s === 'tr[data-song]' ? {classList: {contains: () => true}} : null;
 for (const m of [logo, row]) m.classList.toggle = (c, on) => { if (on) m.has.add(c); else m.has.delete(c); };
 page = [logo, row];
 const moving = () => page.map(m => !!m.canvas);
 Lib.songs.set('gta', {id: 'gta', title: 'Hot Together', artistName: 'The Pointer Sisters', albumName: '', durationMs: 1000, transient: true});
 S.cur = {key: 1, song: 'gta'}; S.playing = true;
 try {
  // The GTA logo is built at the start, or with the first GTA song once its picture can be drawn.
  player.onPlayerChange(); player.mountGtaBrand?.(); await null;
  assert.deepEqual([brand.dataset.gta, moving()], ['in', [true, true]], 'it is still seen while the GTA logo comes');
  t.mock.timers.tick(6000); changed();
  assert.deepEqual([brand.dataset.gta, moving()], ['on', [false, true]]);
  Lib.songs.set('next', {id: 'next', title: 'Another', artistName: 'Someone', albumName: '', durationMs: 1000, transient: true});
  S.cur = {key: 2, song: 'next'}; player.onPlayerChange(); changed();
  assert.deepEqual([brand.dataset.gta, moving()], ['out', [true, true]]);
 } finally { player.unmountGtaBrand(); S.cur = null; S.playing = false; player.onPlayerChange(); delete globalThis.MutationObserver; }
});

test('a row that was drawn anew leaves nothing running', () => {
 const old = mark('s');
 page = [old]; syncMarks(); tell([30, 22]);
 old.isConnected = false; page = [];
 frame(0);
 assert.equal(watched.size, 0);
 assert.equal(old.canvas, null);
});

test('the bars take the still mark\'s colour, also after it changed, and the Christmas logo is ice and snow', () => {
 const logo = mark('m', 'brand-mark'), row = mark('s');
 page = [logo, row]; syncMarks(); for (const c of [...watched.keys()]) tell([30, 22], c);
 const colours = () => page.map(m => m.canvas.bars[0].colour);
 assert.deepEqual(colours(), [fill, fill]);
 fill = 'rgb(1, 2, 3)';
 document.documentElement.classList.add('christmas');
 syncMarks(); frame(0);
 assert.equal(colours()[1], 'rgb(1, 2, 3)', 'only the logo is ice');
 logo.canvas.bars.forEach(({bar: [, y, , h], colour}, i) => {
  assert.deepEqual(colour.stops, ICE);
  near(colour.line[3], y + h, 'the ice stands at the foot of bar ' + i);
  near(colour.line[3] - colour.line[1], Math.max(...HEIGHTS.m[i]), 'as tall as the bar gets');
 });
});
