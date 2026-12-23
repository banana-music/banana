// Song change animation: the reusable kit helper and the real app places (player bar, Now playing,
// sidebar cover) driven through Sim / host snapshots against a small DOM + Web Animations stand-in.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, localId } from './env.mjs';

const env = installEnv();
window.matchMedia = globalThis.matchMedia;
window.addEventListener = () => {};
globalThis.addEventListener = () => {};
globalThis.ResizeObserver = class { observe() {} disconnect() {} };
globalThis.setInterval = () => 0;

// ---------- tiny DOM + WAAPI stand-in ----------
const animations = [];
class FakeAnim {
 constructor(el, frames, options) {
  this.el = el; this.frames = frames; this.options = options;
  this.cancelled = false; this.currentTime = null; this.playState = 'running';
  this.finished = new Promise(resolve => { this._resolve = resolve; });
 }
 cancel() { this.cancelled = true; }
 finish() { if (!this.cancelled) { this.playState = 'finished'; this._resolve(); } }
 pause() { this.playState = 'paused'; }
 play() { this.playState = 'running'; }
}
class FakeEl {
 constructor(tag = 'div', cls = '') {
  this.tagName = tag.toUpperCase();
  this._classes = new Set(String(cls).split(/\s+/).filter(Boolean));
  this.children = []; this.parentNode = null; this.hidden = false; this.open = false;
  this.dataset = {}; this.attributes = {}; this.anims = [];
  this.style = { setProperty() {}, removeProperty() {} };
  this.classList = {
   add: (...c) => c.forEach(x => this._classes.add(x)),
   remove: (...c) => c.forEach(x => this._classes.delete(x)),
   toggle: (c, on) => { const v = on === undefined ? !this._classes.has(c) : !!on; if (v) this._classes.add(c); else this._classes.delete(c); return v; },
   contains: c => this._classes.has(c)
  };
 }
 get className() { return [...this._classes].join(' '); }
 set className(v) { this._classes = new Set(String(v).split(/\s+/).filter(Boolean)); }
 get innerHTML() { return this._html || ''; }
 set innerHTML(v) { this._html = String(v); if (this.onHtml) this.onHtml(this._html); }
 get outerHTML() { return this._html || ''; }
 set outerHTML(v) { this._html = String(v); if (this.onHtml) this.onHtml(this._html); }
 get textContent() { return this._text || ''; }
 set textContent(v) { this._text = String(v); }
 setAttribute(k, v) { this.attributes[k] = String(v); }
 removeAttribute(k) { delete this.attributes[k]; }
 getAttribute(k) { return k in this.attributes ? this.attributes[k] : null; }
 appendChild(child) { if (child.parentNode) child.parentNode.removeChild(child); child.parentNode = this; this.children.push(child); return child; }
 append(...all) { all.forEach(child => this.appendChild(child)); }
 prepend(child) { this.appendChild(child); this.children.unshift(this.children.pop()); }
 removeChild(child) { const i = this.children.indexOf(child); if (i >= 0) this.children.splice(i, 1); child.parentNode = null; }
 remove() { if (this.parentNode) this.parentNode.removeChild(this); }
 addEventListener() {} focus() {} showModal() { this.open = true; } close() { this.open = false; }
 cloneNode(deep) {
  const c = new FakeEl(this.tagName, this.className);
  c._html = this._html; c._text = this._text; c.src = this.src; c.alt = this.alt;
  c.rect = this.rect; c._computed = this._computed;
  Object.keys(this.style).forEach(k => { c.style[k] = this.style[k]; });
  if (deep) c.children = this.children.map(child => { const copy = child.cloneNode(true); copy.parentNode = c; return copy; });
  return c;
 }
 animate(frames, options) {
  const a = new FakeAnim(this, frames, options);
  this.anims.push(a); animations.push(a); return a;
 }
 querySelector() { return null; }
 querySelectorAll() { return []; }
 getBoundingClientRect() { return this.rect || { left: 0, top: 0, width: 0, height: 0, right: 0, bottom: 0 }; }
}
const ghostsIn = el => el ? el.children.filter(c => c.className.includes('song-ghost')) : [];
const active = () => animations.filter(a => !a.cancelled);
const resetAnims = () => { animations.length = 0; };

// ---------- the three app places: fresh cover/title/artist nodes whenever markup is replaced ----------
const ui = { np: {node: null, cover: null, title: null, artist: null}, bar: {root: null, slot: null, cover: null, title: null, artist: null}, side: {node: null, cover: null} };
let covers = 0;
function freshCover(cls, rect) { const c = new FakeEl('span', cls); c.rect = rect; c._html = '<svg viewBox="0 0 100 100" data-n="' + ++covers + '"></svg>'; return c; }
function setupNp() {
 const node = new FakeEl('aside', 'np');
 node.rect = { left: 0, top: 0, width: 340, height: 700, right: 340, bottom: 700 };
 node.onHtml = html => {
  node.children = [];
  const blank = /class="[^"]*\bblank\b/.test(html);
  ui.np.cover = /class="art bigart"/.test(html) && !blank ? freshCover('art bigart', { left: 24, top: 100, width: 292, height: 292, right: 316, bottom: 392 }) : null;
  const hasTitle = /class="nptitle"/.test(html);
  ui.np.title = hasTitle ? new FakeEl('h3', 'ellipsis') : null;
  if (hasTitle) { ui.np.title._html = /<h3[^>]*>(.*?)<\/h3>/.exec(html)[1]; new FakeEl().appendChild(ui.np.title); }
  ui.np.artist = hasTitle ? new FakeEl('div', 'sub ellipsis') : null;
 };
 ui.np.node = node;
}
function setupBar() {
 const root = new FakeEl('div', 'now'); root.id = 'barNow';
 root.onHtml = html => {
  ui.bar.slot = /class="barcover"/.test(html) ? new FakeEl('div', 'barcover') : null;
  if (ui.bar.slot) {
   ui.bar.slot.rect = { left: 24, top: 16, width: 56, height: 56, right: 80, bottom: 72 };
   ui.bar.cover = freshCover('art', { left: 24, top: 16, width: 56, height: 56, right: 80, bottom: 72 });
  } else ui.bar.cover = null;
  ui.bar.title = /class="tl\b/.test(html) ? new FakeEl('div', 'tl ellipsis') : null;
  ui.bar.artist = /class="ar\b/.test(html) ? new FakeEl('div', 'ar ellipsis') : null;
 };
 ui.bar.root = root;
}
function setupSide() {
 const node = new FakeEl('div', 'sidecover'); node.id = 'sideCover'; node.hidden = true;
 node.rect = { left: 16, top: 850, width: 208, height: 208, right: 224, bottom: 1058 };
 node.onHtml = html => {
  node.children = [];
  ui.side.cover = html ? freshCover('art', { left: 16, top: 850, width: 208, height: 208, right: 224, bottom: 1058 }) : null;
 };
 ui.side.node = node;
}
setupNp(); setupBar(); setupSide();
const fallbackQuery = document.querySelector.bind(document);
document.querySelector = s => {
 if (s === '#np') return ui.np.node;
 if (s === '#np .bigart:not(.song-ghost):not(.blank):not(.coverfold)') return ui.np.cover || null;
 if (s === '#np .nptitle h3') return ui.np.title || null;
 if (s === '#np .nptitle .sub') return ui.np.artist || null;
 if (s === '#barNow') return ui.bar.root;
 if (s === '#barNow .barcover') return ui.bar.slot || null;
 if (s === '#barNow .barcover .art:not(.song-ghost)') return ui.bar.cover || null;
 if (s === '#barNow .tl') return ui.bar.title || null;
 if (s === '#barNow .ar') return ui.bar.artist || null;
 if (s === '#sideCover') return ui.side.node;
 if (s === '#sideCover .art:not(.song-ghost)') return ui.side.cover || null;
 return fallbackQuery(s);
};
globalThis.getComputedStyle = el => el && el._computed ? el._computed : { paddingLeft: '40px', transform: 'none', opacity: '1' };
env.el('#app').append = () => {};

const host = await import('../../ui/js/host.js');
const { Sim, A, onBridge } = host;
const state = await import('../../ui/js/state.js');
const { S, store, loadLibrary, curSong } = state;
const { DEMO } = await import('../../ui/js/demo.js');
const transition = await import('../../ui/js/player/songTransition.js');
const { BLEND, refitBlend, useBackdrop } = await import('../../ui/js/player/crossfadeBlend.js');
const { onPlayerChange, toggleCoverInSidebar, resetNPKey } = await import('../../ui/js/player/nowplaying.js');
const { applySettings } = await import('../../ui/js/appearance.js');
const { applyMotion, initMotion } = await import('../../ui/js/motion.js');
const { noteSongDirection, takeSongDirection } = transition;

const ids = [...DEMO.songs.map(s => s.id)];
loadLibrary(DEMO);
store.settings.resume = false;
resetNPKey();
// The very first song mounting is the real page start: it must not animate.
Sim.start(ids.slice(), 0, null);
Sim.hist.length = 0;
const firstMountedId = curSong() ? curSong().id : null;
const mountAnimations = animations.length;
const mountGhosts = ghostsIn(ui.bar.slot).length + ghostsIn(ui.np.node).length + ghostsIn(ui.side.node).length;

function goto(index) {
 transition.settleSongTransitions();
 Sim.start(ids.slice(), index, null);
 Sim.hist.length = 0;
 S.repeat = 'off';
 transition.settleSongTransitions();
 resetAnims();
}
const ghostCount = () => ghostsIn(ui.bar.slot).length + ghostsIn(ui.np.node).length + ghostsIn(ui.side.node).length;
const animsOn = el => active().filter(a => a.el === el);
const animWith = (el, easing) => animsOn(el).find(a => a.options && a.options.easing === easing);

test('the kit values match SPEC exactly and reduced motion prefers an explicit app setting, else the OS query', () => {
 assert.deepEqual(transition.SONG_TRANSITION, {
  out: { duration: 260, delay: 0, easing: 'cubic-bezier(.4, 0, 1, 1)', to: { translateY: -0.08, scale: 0.94, opacity: 0 } },
  coverIn: { duration: 640, delay: 60, easing: 'cubic-bezier(.34, 1.56, .64, 1)', from: { translateY: 0.14, scale: 0.88 } },
  coverFade: { duration: 220, delay: 60, easing: 'ease-out' },
  titleIn: { duration: 380, delay: 40, easing: 'cubic-bezier(.22, 1, .36, 1)', fromY: 8 },
  artistIn: { duration: 380, delay: 90, easing: 'cubic-bezier(.22, 1, .36, 1)', fromY: 8 },
  // The player bar's skip motion from the play bar handoff: 18px from the skipped side, .34s, text .04s later.
  skip: { duration: 340, textDelay: 40, easing: 'cubic-bezier(.2, .8, .2, 1)', fromX: 18 }
 });
 env.os.set('(prefers-reduced-motion: reduce)', true);
 assert.equal(transition.prefersReducedMotion(undefined), true);
 assert.equal(transition.prefersReducedMotion(true), true);
 assert.equal(transition.prefersReducedMotion(false), false);
 env.os.set('(prefers-reduced-motion: reduce)', false);
 assert.equal(transition.prefersReducedMotion(undefined), false);
});

test('the reusable helper plays next and prev, snaps mid-animation, keeps one ghost, settles and supports a title-only header', async () => {
 resetAnims();
 const slot = new FakeEl('div'); slot.rect = { left: 0, top: 0, width: 292, height: 292, right: 292, bottom: 292 };
 const cover = freshCover('art', { left: 0, top: 0, width: 292, height: 292, right: 292, bottom: 292 });
 const title = new FakeEl('h3'), artist = new FakeEl('div');
 const t = transition.createSongTransition({ slot, cover, title, artist });
 assert.equal(animations.length, 0, 'creating the place does not animate');
 t.snapshot();
 assert.equal(ghostsIn(slot).length, 1, 'snapshot adds one ghost');
 t.run({ direction: 'next', reducedMotion: false });
 const outNext = animWith(ghostsIn(slot)[0], 'cubic-bezier(.4, 0, 1, 1)');
 assert.match(outNext.frames[1].transform, /translateY\(-8%\) scale\(0\.94\)/);
 assert.equal(outNext.options.duration, 260);
 const moveNext = animWith(cover, 'cubic-bezier(.34, 1.56, .64, 1)');
 assert.match(moveNext.frames[0].transform, /translateY\(14%\) scale\(0\.88\)/);
 assert.equal(moveNext.frames[1].transform, 'none');
 assert.equal(moveNext.options.duration, 640); assert.equal(moveNext.options.delay, 60);
 const fade = animWith(cover, 'ease-out');
 assert.deepEqual(fade.frames, [{ opacity: 0 }, { opacity: 1 }]);
 assert.equal(fade.options.duration, 220); assert.equal(fade.options.delay, 60);
 const titleIn = animWith(title, 'cubic-bezier(.22, 1, .36, 1)');
 assert.match(titleIn.frames[0].transform, /translateY\(8px\)/);
 assert.equal(titleIn.options.duration, 380); assert.equal(titleIn.options.delay, 40);
 const artistIn = animsOn(artist).find(a => a.options.delay === 90);
 assert.match(artistIn.frames[0].transform, /translateY\(8px\)/);
 ghostsIn(slot)[0].anims[0].finish();
 await Promise.resolve();
 assert.equal(ghostsIn(slot).length, 0, 'finished ghost removed');

 resetAnims();
 t.snapshot(); t.run({ direction: 'prev', reducedMotion: false });
 assert.match(animWith(ghostsIn(slot)[0], 'cubic-bezier(.4, 0, 1, 1)').frames[1].transform, /translateY\(8%\) scale\(0\.94\)/);
 assert.match(animWith(cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(-14%\) scale\(0\.88\)/);
 assert.match(animWith(title, 'cubic-bezier(.22, 1, .36, 1)').frames[0].transform, /translateY\(-8px\)/);
 cover._computed = { transform: 'matrix(0.95, 0, 0, 0.95, 0, -6)', opacity: '0.6' };
 const beforeOld = active().slice();
 t.snapshot();
 assert.equal(ghostsIn(slot).length, 1, 'one ghost per slot');
 const ghost = ghostsIn(slot)[0];
 assert.equal(ghost.style.transform, 'matrix(0.95, 0, 0, 0.95, 0, -6)');
 assert.equal(ghost.style.opacity, '0.6');
 t.run({ direction: 'next', reducedMotion: false });
 assert.ok(beforeOld.every(a => a.cancelled), 'previous run cancelled');
 assert.equal(ghostsIn(slot).length, 1);
 t.settle();
 assert.equal(ghostsIn(slot).length, 0);
 assert.equal(active().length, 0);

 resetAnims();
 cover._computed = null;
 t.snapshot();
 t.run({ direction: 'next', reducedMotion: true });
 assert.equal(ghostsIn(slot).length, 0);
 assert.equal(active().length, 0);

 // Turning reduced motion on mid-run settles the reusable helper too (no ghost or animation left).
 resetAnims();
 t.snapshot(); t.run({ direction: 'next', reducedMotion: false });
 assert.ok(active().length > 0 && ghostsIn(slot).length === 1);
 store.settings.reduceMotion = true;
 applyMotion();
 assert.equal(active().length, 0, 'helper animations cancelled');
 assert.equal(ghostsIn(slot).length, 0, 'helper ghost removed');
 store.settings.reduceMotion = false;
 applyMotion();

 resetAnims();
 const lyricTitle = new FakeEl('h3'), lyricArtist = new FakeEl('div');
 const lyrics = transition.createSongTransition({ slot: null, cover: null, title: lyricTitle, artist: lyricArtist });
 lyrics.snapshot(); lyrics.run({ direction: 'next', reducedMotion: false });
 assert.equal(active().length, 2);
 assert.match(animWith(lyricTitle, 'cubic-bezier(.22, 1, .36, 1)').frames[0].transform, /translateY\(8px\)/);
 lyrics.settle();
 assert.equal(active().length, 0);
});

test('a finished reusable helper unregisters on natural completion and an earlier run cannot unregister a newer one', async () => {
 resetAnims();
 const slot = new FakeEl('div'); slot.rect = { left: 0, top: 0, width: 292, height: 292, right: 292, bottom: 292 };
 const cover = freshCover('art', { left: 0, top: 0, width: 292, height: 292, right: 292, bottom: 292 });
 const title = new FakeEl('h3'), artist = new FakeEl('div');
 const t = transition.createSongTransition({ slot, cover, title, artist });
 const flush = async () => { for (let i = 0; i < 4; i++) await Promise.resolve(); };
 assert.equal(transition.activeHelperCount(), 0, 'no helper before running');
 t.snapshot(); t.run({ direction: 'next', reducedMotion: false });
 assert.equal(transition.activeHelperCount(), 1, 'running helper registered');
 for (const a of active().slice()) a.finish();
 await flush();
 assert.equal(transition.activeHelperCount(), 0, 'naturally finished helper unregistered');
 assert.equal(ghostsIn(slot).length, 0, 'finished ghost removed');

 resetAnims();
 t.snapshot(); t.run({ direction: 'next', reducedMotion: false });
 const older = active().slice();
 t.snapshot(); t.run({ direction: 'prev', reducedMotion: false });
 const newer = active().filter(a => !a.cancelled);
 assert.ok(older.length > 0 && older.every(a => a.cancelled), 'the newer run cancelled the older one');
 assert.ok(newer.length > 0, 'the newer run is active');
 // The older run's animation promises settle late (a runtime that does not reject cancelled ones).
 for (const a of older) a._resolve();
 await flush();
 assert.equal(transition.activeHelperCount(), 1, 'the older run cannot unregister the newer one');
 assert.equal(ghostsIn(slot).length, 1, 'the older ghost completion cannot remove the newer ghost');
 for (const a of newer) a.finish();
 await flush();
 assert.equal(transition.activeHelperCount(), 0, 'helper unregistered after the newer run finishes');
 assert.equal(ghostsIn(slot).length, 0);
 t.settle();
});

test('the first song mounting shows no animation and no ghost', () => {
 assert.equal(firstMountedId, ids[0]);
 assert.equal(mountAnimations, 0, 'mount never animates');
 assert.equal(mountGhosts, 0);
 assert.ok(ui.bar.cover && ui.np.cover, 'the mounted covers are live elements, without old-cover copies');
});

test('explicit Next, Previous, queue jump and list selection note their directions', () => {
 resetAnims();
 noteSongDirection('next');
 assert.equal(takeSongDirection('a', 'b'), 'next');
 noteSongDirection('prev');
 assert.equal(takeSongDirection('a', 'b'), 'prev');
 // Without an action, only the old queue entry itself back at the front of the new queue means Previous.
 assert.equal(takeSongDirection('entry-a', 'entry-a'), 'prev');
 assert.equal(takeSongDirection('entry-a', 'entry-b'), 'next');
 A.next();
 assert.equal(takeSongDirection('a', 'b'), 'next');
 A.prev();
 assert.equal(takeSongDirection('a', 'b'), 'prev');
 A.jump(7);
 assert.equal(takeSongDirection('a', 'b'), 'next');
 env.take();
});

test('Next and Previous animate bar and Now playing at once in the right direction', () => {
 goto(0); resetAnims();
 Sim.skip(false); // Next / auto-advance direction: new comes from below
 assert.equal(curSong().id, ids[1]);
 assert.equal(ghostCount(), 1, 'only the panel has an old-cover copy: the bar slides the new song in with none');
 for (const ghost of [...ghostsIn(ui.np.node)]) {
  const out = animWith(ghost, 'cubic-bezier(.4, 0, 1, 1)');
  assert.ok(out, 'ghost lifts out');
  assert.match(out.frames[1].transform, /translateY\(-8%\) scale\(0\.94\)/);
  assert.equal(out.frames[1].opacity, 0);
 }
 // The bar's skip motion (play bar handoff): cover, then title and artist .04s later, from 18px to the right for Next.
 for (const [el, delay, fill] of [[ui.bar.cover, 0, 'backwards'], [ui.bar.title, 40, 'both'], [ui.bar.artist, 40, 'both']]) {
  const slide = animWith(el, 'cubic-bezier(.2, .8, .2, 1)');
  assert.ok(slide, 'the bar slides in');
  assert.deepEqual(slide.frames, [{ opacity: 0, transform: 'translateX(18px)' }, { opacity: 1, transform: 'none' }]);
  assert.equal(slide.options.duration, 340); assert.equal(slide.options.delay, delay); assert.equal(slide.options.fill, fill);
 }
 assert.equal(animWith(ui.bar.cover, 'cubic-bezier(.34, 1.56, .64, 1)'), undefined, 'the bar cover has no spring rise');
 for (const cover of [ui.np.cover]) {
  const move = animWith(cover, 'cubic-bezier(.34, 1.56, .64, 1)');
  assert.ok(move, 'new cover rises with the spring');
  assert.match(move.frames[0].transform, /translateY\(14%\) scale\(0\.88\)/);
  assert.equal(move.frames[1].transform, 'none');
  const fade = animWith(cover, 'ease-out');
  assert.equal(fade.options.duration, 220); assert.equal(fade.options.delay, 60);
 }
 assert.match(animWith(ui.np.title, 'cubic-bezier(.22, 1, .36, 1)').frames[0].transform, /translateY\(8px\)/);
 assert.equal(animsOn(ui.np.artist).find(a => a.options.duration === 380).options.delay, 90);
 transition.settleSongTransitions();

 goto(1);
 Sim.skip(false); // puts ids[1] in history and moves to ids[2]
 transition.settleSongTransitions(); resetAnims();
 Sim.prev();
 assert.equal(curSong().id, ids[1]);
 for (const ghost of [...ghostsIn(ui.np.node)]) {
  assert.match(animWith(ghost, 'cubic-bezier(.4, 0, 1, 1)').frames[1].transform, /translateY\(8%\) scale\(0\.94\)/);
 }
 for (const cover of [ui.np.cover]) {
  assert.match(animWith(cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(-14%\) scale\(0\.88\)/);
 }
 // Previous mirrors the bar's slide: from 18px to the left.
 for (const el of [ui.bar.cover, ui.bar.title, ui.bar.artist]) assert.equal(animWith(el, 'cubic-bezier(.2, .8, .2, 1)').frames[0].transform, 'translateX(-18px)');
 assert.match(animWith(ui.np.title, 'cubic-bezier(.22, 1, .36, 1)').frames[0].transform, /translateY\(-8px\)/);
 transition.settleSongTransitions();
});

test('picking from a list, jumping in the queue, auto-advance and media-key Previous all choose the right direction', () => {
 goto(0); resetAnims();
 Sim.start(ids.slice(), 3, null); // picking a song from a list/page
 assert.equal(curSong().id, ids[3]);
 assert.match(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(14%\) scale\(0\.88\)/);
 transition.settleSongTransitions(); resetAnims();
 const nextKey = S.up[0] && S.up[0].key;
 assert.ok(nextKey, 'the list queued songs after the pick');
 Sim.jump(nextKey);
 assert.match(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(14%\) scale\(0\.88\)/);
 transition.settleSongTransitions(); resetAnims();
 const autoFrom = curSong().id;
 Sim.skip(true); // a song ending and the next one starting
 assert.notEqual(curSong().id, autoFrom);
 assert.match(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(14%\) scale\(0\.88\)/);
 transition.settleSongTransitions(); resetAnims();

 // A media-key Previous sends no UI action; the snapshot puts the old current entry back at the front of its queue.
 const track = n => ({ identity: { local: localId(900 + n) }, title: 'Media ' + n, durationMs: 180000 });
 const entry = (id, n) => ({ entry: { id, track: track(n) }, availability: { state: 'confirmed' } });
 onBridge({ op: 'snapshot', payload: { state: 'open', current: entry(20, 1), lane: [entry(21, 2)], picks: [], playing: true, position_ms: 0 } });
 transition.settleSongTransitions(); resetAnims();
 onBridge({ op: 'snapshot', payload: { state: 'open', current: entry(21, 2), lane: [entry(20, 1)], picks: [], playing: true, position_ms: 0 } });
 assert.match(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(-14%\) scale\(0\.88\)/);
 transition.settleSongTransitions();
});

test('fast repeated skips cancel the previous run, keep one ghost per place and settle on the newest song', () => {
 goto(0); resetAnims();
 Sim.skip(false); // -> ids[1], animation running
 assert.equal(curSong().id, ids[1]);
 const firstRun = active().slice();
 assert.ok(firstRun.length > 0);
 const oldNpCover = ui.np.cover._html;
 ui.np.cover._computed = { transform: 'matrix(0.9, 0, 0, 0.9, 0, 22)', opacity: '0.7' };
 Sim.skip(false); // fast skip -> ids[2]
 assert.equal(curSong().id, ids[2]);
 assert.ok(firstRun.every(a => a.cancelled), 'the earlier animations are cancelled');
 assert.equal(ghostCount(), 1, 'still one old-cover copy in the panel; the bar keeps none');
 assert.equal(ghostsIn(ui.np.node)[0]._html, oldNpCover);
 assert.equal(ghostsIn(ui.np.node)[0].style.transform, 'matrix(0.9, 0, 0, 0.9, 0, 22)', 'the newest ghost froze the mid-animation cover');
 assert.match(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(14%\) scale\(0\.88\)/);
 assert.ok(animWith(ui.bar.cover, 'cubic-bezier(.2, .8, .2, 1)'), 'the bar slides the newest song in');
 Sim.skip(false); // -> ids[3]
 assert.equal(curSong().id, ids[3]);
 assert.equal(ghostCount(), 1);
 assert.equal(ghostsIn(ui.bar.slot).length, 0);
 assert.equal(ghostsIn(ui.np.node).length, 1);
 transition.settleSongTransitions();
});

test('replay and seek to zero are no-ops with no animation and no ghost', () => {
 goto(0); resetAnims();
 S.repeat = 'one';
 Sim.skip(true); // repeat one restarts the same song
 assert.equal(curSong().id, ids[0]);
 assert.equal(active().length, 0); assert.equal(ghostCount(), 0);
 S.repeat = 'off';
 Sim.seek(5000);
 Sim.prev(); // past the 3 s threshold: restarts the same song
 assert.equal(curSong().id, ids[0]);
 assert.equal(active().length, 0); assert.equal(ghostCount(), 0);
});

test('enlarging, shrinking and hiding a place settle the transition, leave no ghost and show no flash', () => {
 goto(0); resetAnims();
 store.coverInSidebar = false;
 if (ui.side.node.hidden === false) toggleCoverInSidebar(false);
 Sim.skip(false); // animation on bar and panel
 assert.equal(ghostCount(), 1, 'the panel keeps its old-cover copy; the bar slides without one');
 toggleCoverInSidebar(true); // move the cover to the sidebar mid-animation
 assert.equal(active().length, 0, 'moving the cover cancels running animations');
 assert.equal(ghostCount(), 0, 'no old-cover copy survives the move');
 assert.ok(ui.side.cover && !ui.side.node.hidden, 'sidebar cover is live');
 assert.equal(ui.bar.slot, null, 'bar cover left');
 assert.equal(ui.np.cover, null, 'panel cover left');
 assert.ok(ui.np.title, 'panel title is shown straight away');

 resetAnims();
 Sim.skip(false);
 assert.equal(ghostsIn(ui.side.node).length, 1, 'one ghost over the sidebar cover');
 assert.match(animWith(ghostsIn(ui.side.node)[0], 'cubic-bezier(.4, 0, 1, 1)').frames[1].transform, /translateY\(-8%\) scale\(0\.94\)/);
 assert.equal(ghostsIn(ui.bar.slot).length + ghostsIn(ui.np.node).length, 0, 'no cover copies where there is no cover');
 toggleCoverInSidebar(false); // shrink back mid-animation
 assert.equal(active().length, 0);
 assert.equal(ghostCount(), 0);
 assert.ok(ui.bar.cover && ui.np.cover && ui.side.node.hidden && ui.side.cover === null);

 // Hiding Now playing settles its place (the nearest equivalent to switching panel tabs).
 resetAnims();
 Sim.skip(false);
 assert.equal(ghostsIn(ui.np.node).length, 1);
 store.settings.showNowPlaying = false;
 applySettings();
 assert.equal(ghostsIn(ui.np.node).length, 0);
 assert.equal(active().filter(a => a.el === ui.np.cover || a.el === ui.np.title || a.el === ui.np.artist || ui.np.node.children.includes(a.el)).length, 0);
 store.settings.showNowPlaying = true;
 applySettings();
 transition.settleSongTransitions();
});

test('reduced motion from the app setting or the OS swaps instantly with no ghost or animation', () => {
 goto(0); resetAnims();
 env.classes.add('reduce-motion');
 Sim.skip(false);
 assert.equal(active().length, 0); assert.equal(ghostCount(), 0);
 env.classes.delete('reduce-motion');

 store.settings.reduceMotion = false;
 env.os.set('(prefers-reduced-motion: reduce)', true);
 applyMotion();
 assert.equal(env.classes.has('reduce-motion'), true);
 Sim.skip(false);
 assert.equal(active().length, 0); assert.equal(ghostCount(), 0);
 env.os.set('(prefers-reduced-motion: reduce)', false);
 applyMotion();
 assert.equal(env.classes.has('reduce-motion'), false);
});

test('a repeated song under another queue entry stays Next; only the old queue entry itself animates as Previous', () => {
 const track = n => ({ identity: { local: localId(950 + n) }, title: 'Repeat ' + n, durationMs: 180000 });
 const entry = (id, n) => ({ entry: { id, track: track(n) }, availability: { state: 'confirmed' } });
 const snap = (current, lane) => onBridge({ op: 'snapshot', payload: { state: 'open', current, lane, picks: [], playing: true, position_ms: 0 } });
 snap(entry(40, 1), [entry(41, 2), entry(42, 1)]); // current A(40), then B(41), then another occurrence of A(42)
 transition.settleSongTransitions(); resetAnims();
 // Native Next or auto-advance: current B(41), queue front A(42). The front song matches the old song,
 // but it is a different queue entry, so the new song still rises from below.
 snap(entry(41, 2), [entry(42, 1)]);
 assert.match(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(14%\) scale\(0\.88\)/);
 for (const ghost of [...ghostsIn(ui.bar.slot), ...ghostsIn(ui.np.node)]) {
  assert.match(animWith(ghost, 'cubic-bezier(.4, 0, 1, 1)').frames[1].transform, /translateY\(-8%\) scale\(0\.94\)/);
 }
 transition.settleSongTransitions(); resetAnims();
 // A media-key Previous puts the old current entry B(41) back at the front of the queue and returns to A(40).
 snap(entry(40, 1), [entry(41, 2), entry(42, 1)]);
 assert.match(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(-14%\) scale\(0\.88\)/);
 assert.match(animWith(ghostsIn(ui.np.node)[0], 'cubic-bezier(.4, 0, 1, 1)').frames[1].transform, /translateY\(8%\) scale\(0\.94\)/);
 transition.settleSongTransitions(); resetAnims();
 // A(40) can't play: it goes back to the front of the queue with its reason, and the music went on.
 const failed = { ...entry(40, 1), availability: { state: 'unavailable', reason: 'fileMissing' } };
 snap(entry(41, 2), [failed, entry(42, 1)]);
 assert.match(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(14%\) scale\(0\.88\)/);
 // Previous from a song that stopped the music with its reason still counts as Previous.
 snap(failed, [entry(41, 2)]);
 transition.settleSongTransitions(); resetAnims();
 snap(entry(43, 3), [failed, entry(41, 2)]);
 assert.match(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(-14%\) scale\(0\.88\)/);
 transition.settleSongTransitions();
});

test('a crossfade fades the old cover for as long as the sound does and changes the text once in the middle', async () => {
 const track = n => ({ identity: { local: localId(970 + n) }, title: 'Fade ' + n, durationMs: 180000 });
 const snap = (n, over = {}) => onBridge({ op: 'snapshot', payload: { state: 'open', current: { entry: { id: 60 + n, track: track(n) }, availability: { state: 'confirmed' } }, lane: [], picks: [], playing: true, position_ms: 0, ...over } });
 const oldCover = () => ghostsIn(ui.np.cover)[0];
 const fade = n => { snap(n); transition.settleSongTransitions(); resetAnims(); snap(n + 1, { crossfade_ms: 6000 }); };
 const running = () => active().filter(a => a.playState === 'running').length;
 const oldTitleNow = () => ghostsIn(ui.np.title.parentNode)[0];
 fade(1);
 const [cover] = animsOn(oldCover());
 assert.deepEqual([cover.frames, cover.options.easing], [[{ opacity: 1 }, { opacity: 0 }], 'linear']);
 assert.ok(Math.abs(cover.options.duration - 6000) < 100, 'as long as the mix: ' + cover.options.duration);
 assert.equal(ghostsIn(ui.bar.cover).length, 1, 'the player bar fades too');
 assert.equal(animsOn(ui.np.cover).length, 0, 'the new cover does not rise or spring');
 const oldTitle = ghostsIn(ui.np.title.parentNode)[0];
 assert.equal(oldTitle.innerHTML, 'Fade 1');
 assert.equal(oldTitle.attributes['aria-hidden'], 'true');
 for (const a of [...animsOn(oldTitle), ...animsOn(ui.np.title)]) {
  assert.ok(a.options.delay > 2700 && a.options.delay + a.options.duration < 3400, 'around the middle, in under a second');
 }
 // Pause holds it, Play goes on, and the song's own position corrects the clock.
 snap(2, { crossfade_ms: 6000, playing: false, position_ms: 2000 });
 assert.equal(running(), 0);
 assert.ok(Math.abs(cover.currentTime - 2000) < 100);
 snap(2, { crossfade_ms: 6000, position_ms: 2000 });
 assert.equal(cover.playState, 'running');
 // A redraw of the panel gets the copy back, still the same fade.
 const copy = oldCover();
 resetNPKey(); snap(2, { crossfade_ms: 6000, position_ms: 2100 });
 assert.equal(oldCover(), copy);
 assert.equal(cover.cancelled, false);
 // The clock is corrected to before the text change, after the old title had already gone: both lines go back.
 const [out] = animsOn(oldTitleNow()), [into] = animsOn(ui.np.title);
 out.playState = 'finished'; out.currentTime = 3025; into.currentTime = 3060;
 snap(2, { crossfade_ms: 6000, position_ms: 2100 });
 assert.ok(Math.abs(out.currentTime - 2100) < 100 && Math.abs(into.currentTime - 2100) < 100);
 // A position alone corrects it too.
 onBridge({ op: 'position', payload: { entry: 62, position_ms: 1500 } });
 assert.ok(Math.abs(into.currentTime - 1500) < 100);
 // Past its end it is left alone.
 out.playState = 'finished'; out.currentTime = 3025;
 snap(2, { crossfade_ms: 6000, position_ms: 4000 });
 assert.equal(out.currentTime, 3025);
 // The host says the mix is over (a seek, or Crossfade switched off): what is left goes at once.
 snap(2, { position_ms: 90000 });
 assert.equal(cover.cancelled, true);
 assert.equal(animsOn(copy).at(-1).options.duration, 220);
 for (const a of active()) a.finish();
 await new Promise(resolve => setImmediate(resolve));
 assert.equal(ghostsIn(ui.np.cover).length + ghostsIn(ui.bar.cover).length + ghostsIn(ui.np.title.parentNode).length, 0);
 // Another song in the middle, and reduced motion, leave nothing of it behind.
 fade(3); snap(5);
 assert.ok(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)'), 'a skip keeps the ordinary song change');
 assert.equal(ghostsIn(ui.np.cover).length, 0);
 fade(6);
 env.os.set('(prefers-reduced-motion: reduce)', true); applyMotion();
 assert.equal(active().length, 0);
 resetAnims(); snap(8, { crossfade_ms: 6000 });
 assert.equal(animations.length, 0, 'a plain change');
 env.os.set('(prefers-reduced-motion: reduce)', false); applyMotion(); snap(8);
});

test('the blurred background of full screen fades with the cover, inside its own copies', async () => {
 const track = n => ({ identity: { local: localId(980 + n) }, title: 'Back ' + n, durationMs: 180000 });
 const snap = (n, over = {}) => onBridge({ op: 'snapshot', payload: { state: 'open', current: { entry: { id: 80 + n, track: track(n) }, availability: { state: 'confirmed' } }, lane: [], picks: [], playing: true, position_ms: 0, ...over } });
 const create = document.createElement;
 document.createElement = tag => new FakeEl(tag);
 const art = new FakeEl('div', 'fs-art'), copies = [1, 2, 3].map(() => new FakeEl('div', 'fs-copy'));
 // What fullscreenMotion.js does: a new picture goes under the old one that still fades, and replaces the rest.
 const paint = () => { for (const c of copies) { for (const x of [...c.children]) if (!x.className.includes('song-ghost')) x.remove(); c.prepend(new FakeEl('canvas')); } refitBlend(); };
 useBackdrop(() => ({ cover: ui.np.title.innerHTML, copies, art, glow: '1 2 3' }));
 const held = () => copies[0].children.filter(c => c.className.includes('fs-held'));
 const settled = () => copies.every(c => c.children.length === 1 && !ghostsIn(c).length && !held().length) && !art.children.length;
 const fade = (n, over) => { snap(n); transition.settleSongTransitions(); paint(); resetAnims(); snap(n + 1, { crossfade_ms: 6000, ...over }); };
 try {
  fade(1);
  // The new picture is still loading: the old one stays whole, and the new glow waits with it.
  assert.equal(copies[0].children.length, 1);
  assert.equal(animsOn(ghostsIn(copies[0])[0]).length, 0);
  assert.deepEqual(animsOn(art).map(a => [a.frames[1].opacity, a.playState]), [[0, 'paused']]);
  snap(2, { crossfade_ms: 6000, position_ms: 2000 }); paint();
  for (const c of copies) {
   const [a] = animsOn(ghostsIn(c)[0]);
   assert.deepEqual([a.frames, a.options.easing], [[{ opacity: 1 }, { opacity: 0 }], 'linear']);
   assert.ok(Math.abs(a.options.duration - 4000) < 100, 'the rest of the mix: ' + a.options.duration);
   assert.equal(c.anims.length, 0, 'the copy itself, with its blur and drift, is left alone');
  }
  const old = ghostsIn(copies[0])[0], [a] = animsOn(old);
  assert.deepEqual(animsOn(art).map(x => [x.options.pseudoElement, x.frames[0].opacity, x.frames[1].opacity]), [['::before', 0, 1]]);
  assert.equal(animsOn(art.children[0]).length, 1, 'the old glow leaves as the new one comes');
  // The same clock as the cover.
  snap(2, { crossfade_ms: 6000, playing: false, position_ms: 3000 });
  assert.equal(a.playState, 'paused');
  assert.ok(Math.abs(a.currentTime - 1000) < 100);
  snap(2, { crossfade_ms: 6000, position_ms: 3000 });
  assert.equal(a.playState, 'running');
  // Another view inside full screen ends the cover and the text there, not the background behind it.
  transition.settleSongPlace('fs');
  assert.equal(a.cancelled, false);
  // A seek.
  snap(2, { position_ms: 90000 });
  assert.equal(animsOn(old).at(-1).options.duration, BLEND.endMs);
  for (const x of active()) x.finish();
  await new Promise(resolve => setImmediate(resolve));
  assert.ok(settled(), 'nothing is left of it');
  // A skip keeps the mix as it looks until the next picture is there.
  fade(3); paint(); snap(5);
  assert.equal(held().length, 1);
  assert.equal(ghostsIn(copies[0]).length + art.children.length, 0);
  paint();
  assert.ok(settled());
  // Reduced motion in the middle: the new picture at once.
  fade(6); paint();
  env.os.set('(prefers-reduced-motion: reduce)', true); applyMotion();
  assert.ok(settled());
  env.os.set('(prefers-reduced-motion: reduce)', false); applyMotion();
 } finally {
  useBackdrop(() => null); document.createElement = create; snap(8); transition.settleSongTransitions();
 }
});

test('a song change while Now playing is layout-hidden leaves no animation or old-cover copy waiting on reopen', () => {
 goto(0); resetAnims();
 // Now playing is display:none when the panel is off or in the narrow layout, but its DOM stays mounted.
 ui.np.node._computed = { display: 'none' };
 Sim.skip(false);
 assert.equal(curSong().id, ids[1]);
 assert.equal(ghostsIn(ui.np.node).length, 0, 'no old-cover copy is mounted in the hidden panel');
 assert.equal(active().filter(a => a.el === ui.np.cover || a.el === ui.np.title || a.el === ui.np.artist || ui.np.node.children.includes(a.el)).length, 0, 'the hidden panel starts no animation');
 assert.ok(animWith(ui.bar.cover, 'cubic-bezier(.2, .8, .2, 1)'), 'the visible bar still animates');
 // Reopening it right away shows the new song's live DOM, with no old-cover copy or animation running.
 ui.np.node._computed = null;
 onPlayerChange();
 assert.equal(ghostsIn(ui.np.node).length, 0);
 assert.equal(active().filter(a => a.el === ui.np.cover || a.el === ui.np.title || a.el === ui.np.artist).length, 0);
 transition.settleSongTransitions();
});

test('SoundCloud playlist sounds under one queue entry animate as song changes', () => {
 const MIX = 'https://soundcloud.com/curator/sets/mix';
 const scEntry = (soundUrl, title, artist) => ({
  entry: { id: 70, track: { identity: { soundCloud: MIX }, title, artist, album: null, durationMs: null }, origin: { soundCloud: { soundUrl } } },
  availability: { state: 'confirmed' }
 });
 const snap = current => onBridge({ op: 'snapshot', payload: { state: 'open', current, picks: [], lane: [], playing: true, positionMs: 0 } });
 snap(scEntry('https://soundcloud.com/curator/one', 'First', 'Uploader One'));
 assert.equal(S.cur.song, 'sc.70');
 transition.settleSongTransitions(); resetAnims();
 // The widget advances inside the playlist: the queue entry id stays sc.70, only the current sound changes.
 snap(scEntry('https://soundcloud.com/curator/two', 'Second', 'Uploader Two'));
 assert.equal(S.cur.song, 'sc.70');
 assert.equal(curSong().title, 'Second');
 assert.equal(ghostCount(), 1, 'the panel animates for the new playlist sound');
 assert.ok(animWith(ui.bar.cover, 'cubic-bezier(.2, .8, .2, 1)'), 'and so does the bar');
 assert.match(animWith(ui.np.cover, 'cubic-bezier(.34, 1.56, .64, 1)').frames[0].transform, /translateY\(14%\) scale\(0\.88\)/);
 for (const ghost of [...ghostsIn(ui.np.node)]) {
  assert.match(animWith(ghost, 'cubic-bezier(.4, 0, 1, 1)').frames[1].transform, /translateY\(-8%\) scale\(0\.94\)/);
 }
 transition.settleSongTransitions();
});

test('a credit refresh for the same SoundCloud sound link starts no transition', () => {
 const MIX = 'https://soundcloud.com/curator/sets/mix';
 const SOUND = 'https://soundcloud.com/curator/one';
 const scEntry = (title, artist) => ({
  entry: { id: 71, track: { identity: { soundCloud: MIX }, title, artist, album: null, durationMs: null }, origin: { soundCloud: { soundUrl: SOUND } } },
  availability: { state: 'confirmed' }
 });
 const snap = current => onBridge({ op: 'snapshot', payload: { state: 'open', current, picks: [], lane: [], playing: true, positionMs: 0 } });
 snap(scEntry('First', 'Uploader One'));
 assert.equal(S.cur.song, 'sc.71');
 transition.settleSongTransitions(); resetAnims();
 // Only the title and uploader metadata refresh; the sound link is unchanged, so this is not a song change.
 snap(scEntry('First (Remastered)', 'Uploader Two'));
 assert.equal(curSong().title, 'First (Remastered)');
 assert.equal(curSong().artistName, 'Uploader Two');
 assert.equal(ghostCount(), 0, 'same sound starts no old-cover copies');
 assert.equal(active().length, 0, 'same sound starts no animation');
 transition.settleSongTransitions();
});

test('turning reduced motion on mid-skip settles running animations and drops old-cover copies for app and OS changes', () => {
 goto(0); resetAnims();
 store.settings.reduceMotion = false;
 // The in-app setting flips through applySettings.
 Sim.skip(false);
 assert.ok(active().length > 0 && ghostCount() === 1, 'a transition is running');
 store.settings.reduceMotion = true;
 applySettings();
 assert.equal(env.classes.has('reduce-motion'), true);
 assert.equal(active().length, 0, 'running animations cancelled by the setting');
 assert.equal(ghostCount(), 0, 'old-cover copies removed by the setting');
 store.settings.reduceMotion = false;
 applySettings();
 assert.equal(env.classes.has('reduce-motion'), false);
 // The OS query flips through the media-query listener wired by initMotion.
 initMotion();
 resetAnims();
 Sim.skip(false);
 assert.ok(active().length > 0 && ghostCount() === 1, 'another transition is running');
 env.os.set('(prefers-reduced-motion: reduce)', true);
 assert.equal(env.classes.has('reduce-motion'), true);
 assert.equal(active().length, 0, 'running animations cancelled by the OS change');
 assert.equal(ghostCount(), 0, 'old-cover copies removed by the OS change');
 env.os.set('(prefers-reduced-motion: reduce)', false);
 assert.equal(env.classes.has('reduce-motion'), false);
 transition.settleSongTransitions();
});

test('the appearance change sends the light/dark windowTheme op only when the theme changes', () => {
 resetAnims();
 store.settings.theme = 'dark'; applySettings();
 env.take();
 store.settings.theme = 'light'; applySettings();
 assert.deepEqual(env.take().filter(c => c[0] === 'windowTheme'), [['windowTheme', { light: true }]]);
 store.settings.theme = 'dark'; applySettings();
 assert.deepEqual(env.take().filter(c => c[0] === 'windowTheme'), [['windowTheme', { light: false }]]);
});
