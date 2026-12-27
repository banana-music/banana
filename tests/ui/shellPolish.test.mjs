// PR1 shell polish: resize math and keyboard/drag/spring behaviour, saved state clamps, appearance zoom,
// Settings copy, now-playing mark state and sidebar nav icons.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv, onMac } from './env.mjs';

const env = installEnv();
const { RESIZE, rubberBand, rubberWidth, createResizer } = await import('../../ui/js/shellResize.js');
const { ZOOM, cleanZoom, zoomFactor, zoomedViewport } = await import('../../ui/js/shellZoom.js');
const { store, save, flushSave, KEY, S, loadLibrary } = await import('../../ui/js/state.js');
const { DEMO } = await import('../../ui/js/demo.js');
const { initShellResize } = await import('../../ui/js/shellResizeApp.js');
const { applySettings } = await import('../../ui/js/appearance.js');
const { sectionHtml, renderSettings, nudgeZoom, rangeSetting, setSetting } = await import('../../ui/js/views/settings.js');
const { markPlaying } = await import('../../ui/js/player/nowplaying.js');
const shared = await import('../../ui/js/views/shared.js');
const { BROWSE_LINES, LIBRARY_LINES } = await import('../../ui/js/logic/appleText.js');
const { openMenu, closeMenu } = await import('../../ui/js/ui/menu.js');
const { boxOf } = await import('../../ui/js/slingshot.js');

function makeHandle() {
 const listeners = new Map(), attrs = {}, classes = new Set();
 return {
  attrs, classes,
  setAttribute(k, v) { attrs[k] = String(v); },
  getAttribute(k) { return attrs[k] ?? null; },
  addEventListener(t, f) { if (!listeners.has(t)) listeners.set(t, []); listeners.get(t).push(f); },
  removeEventListener(t, f) { const a = listeners.get(t) || []; const i = a.indexOf(f); if (i >= 0) a.splice(i, 1); },
  setPointerCapture() {},
  classList: {
   add(c) { classes.add(c); }, remove(c) { classes.delete(c); }, contains(c) { return classes.has(c); },
   toggle(c, on) { const v = on === undefined ? !classes.has(c) : !!on; if (v) classes.add(c); else classes.delete(c); return v; }
  },
  fire(type, e = {}) { for (const f of [...(listeners.get(type) || [])]) f({pointerId: 1, clientX: 0, button: 0, preventDefault() {}, ...e}); }
 };
}

test('loaded wording is gone: Apple actions say Play and Shuffle while chips still count loaded songs', () => {
  for (const L of [BROWSE_LINES, LIBRARY_LINES]) {
   assert.equal(L.playLoaded, 'Play');
   assert.equal(L.shuffleLoaded, 'Shuffle');
   assert.equal(L.play, 'Play');
   assert.equal(L.shuffle, 'Shuffle');
  }
  assert.equal(BROWSE_LINES.loadMore, 'Load more');
  assert.equal(LIBRARY_LINES.groupSongs(25), '25 songs');
  assert.doesNotMatch(JSON.stringify([BROWSE_LINES, LIBRARY_LINES]), /loaded songs/i);
});

test('the supplied resize limits, rubber band and width math stay intact', () => {
  assert.deepEqual(RESIZE.limits, {left: {min: 200, max: 360, default: 240}, right: {min: 300, max: 440, default: 340}});
  assert.deepEqual(RESIZE.rubber, {max: 28, falloff: 90});
  assert.deepEqual(RESIZE.springBack, {duration: 420, easing: [0.34, 1.56, 0.64, 1]});
  assert.equal(RESIZE.handleWidth, 14);
  assert.equal(RESIZE.keyboardStep, 16);
  assert.equal(rubberBand(0), 0);
  assert.equal(rubberBand(-10), 0);
  assert.ok(Math.abs(rubberBand(90) - 28 * (1 - Math.exp(-1))) < 1e-12);
  assert.equal(rubberWidth(240, 200, 360), 240, 'inside the limits raw width is drawn');
  assert.ok(Math.abs(rubberWidth(100, 200, 360) - (200 - rubberBand(100))) < 1e-12, 'below min pulls with the band');
  assert.ok(Math.abs(rubberWidth(460, 200, 360) - (360 + rubberBand(100))) < 1e-12, 'above max pulls with the band');
  const pulled = rubberWidth(9999, 200, 360);
  assert.ok(pulled > 387.9 && pulled <= 388, 'the rubber band stops at 28px past a limit, never passing it');
  assert.ok(rubberWidth(-9999, 200, 360) >= 172 && rubberWidth(-9999, 200, 360) < 200);
});

test('resizer clamps initial widths, supports both sides and every keyboard key at the limits', () => {
  const h = makeHandle(), widths = [], commits = [];
  const r = createResizer({handle: h, side: 'left', min: 200, max: 360, initial: 999, onWidth: w => widths.push(w), onCommit: w => commits.push(w), reducedMotion: () => false});
  assert.equal(r.width, 360);
  assert.equal(h.attrs['aria-valuemin'], '200'); assert.equal(h.attrs['aria-valuemax'], '360'); assert.equal(h.attrs['aria-valuenow'], '360');
  r.setWidth(50);
  assert.equal(r.width, 200); assert.equal(h.attrs['aria-valuenow'], '200');
  h.fire('keydown', {key: 'ArrowRight'});
  assert.equal(r.width, 216); assert.equal(commits.at(-1), 216, 'keyboard commits immediately');
  h.fire('keydown', {key: 'ArrowRight', shiftKey: true});
  assert.equal(r.width, 280);
  h.fire('keydown', {key: 'End'});
  assert.equal(r.width, 360);
  const commitsAtMax = commits.length;
  h.fire('keydown', {key: 'ArrowRight'});
  assert.equal(r.width, 360); assert.equal(commits.length, commitsAtMax, 'End limit is clamped with no extra commit');
  h.fire('keydown', {key: 'Home'});
  assert.equal(r.width, 200);
  h.fire('keydown', {key: 'ArrowLeft'});
  assert.equal(r.width, 200);
  h.fire('keydown', {key: 'a'});
  assert.equal(r.width, 200);

  const rh = makeHandle();
  const rr = createResizer({handle: rh, side: 'right', min: 300, max: 440, initial: 300, onWidth() {}, onCommit() {}, reducedMotion: () => false});
  rh.fire('keydown', {key: 'ArrowLeft'});
  assert.equal(rr.width, 316, 'right panel grows toward the left');
  rh.fire('keydown', {key: 'ArrowRight'});
  assert.equal(rr.width, 300);
  rh.fire('keydown', {key: 'End'});
  assert.equal(rr.width, 440);
  rh.fire('keydown', {key: 'ArrowLeft', shiftKey: true});
  assert.equal(rr.width, 440);
  rh.fire('keydown', {key: 'Home'});
  assert.equal(rr.width, 300);
  rh.fire('keydown', {key: 'ArrowRight', shiftKey: true});
  assert.equal(rr.width, 300);
});

test('drag uses the zoom scale, flips on the right, and reduced motion snaps a release back with no spring', () => {
  const h = makeHandle(), widths = [], commits = [];
  const r = createResizer({handle: h, side: 'left', min: 200, max: 360, initial: 240, onWidth: w => widths.push(w), onCommit: w => commits.push(w), reducedMotion: () => false, scale: () => 1.25});
  h.fire('pointerdown', {clientX: 1000});
  assert.ok(h.classes.has('is-dragging') && env.classes.has('rz-active'), 'drag marks the handle and whole page');
  h.fire('pointermove', {clientX: 1125});
  assert.ok(Math.abs(r.width - 340) < 1e-9, '125 visual pixels at 1.25 zoom is 100 CSS pixels');
  assert.ok(Math.abs(widths.at(-1) - 340) < 1e-9);
  h.fire('pointerup', {clientX: 1125});
  assert.equal(commits.at(-1), 340);
  assert.ok(!h.classes.has('is-dragging') && !env.classes.has('rz-active'));

  const rh = makeHandle();
  const rr = createResizer({handle: rh, side: 'right', min: 300, max: 440, initial: 340, onWidth() {}, onCommit() {}, reducedMotion: () => false, scale: () => 1});
  rh.fire('pointerdown', {clientX: 800});
  rh.fire('pointermove', {clientX: 760});
  assert.equal(rr.width, 380, 'dragging the right divider left widens the panel');
  rh.fire('pointerup', {clientX: 760});

  const reduced = makeHandle(), reducedCommits = [];
  const rm = createResizer({handle: reduced, side: 'left', min: 200, max: 360, initial: 360, onWidth() {}, onCommit: w => reducedCommits.push(w), reducedMotion: () => true, scale: () => 1});
  reduced.fire('pointerdown', {clientX: 500});
  reduced.fire('pointermove', {clientX: 600});
  reduced.fire('pointerup', {clientX: 600});
  assert.equal(rm.width, 360);
  assert.deepEqual(reducedCommits, [360], 'reduced motion commits the clamped limit at once');
});

test('on a Mac a press with Control is the right button and does not resize; on Windows it still does', () => {
  const drag = how => {
    const h = makeHandle(), commits = [];
    createResizer({handle: h, side: 'left', min: 200, max: 360, initial: 240, onWidth() {}, onCommit: w => commits.push(w), reducedMotion: () => true});
    h.fire('pointerdown', {clientX: 0, ...how});
    const marked = h.classes.has('is-dragging');
    h.fire('pointermove', {clientX: 50, ...how});
    h.fire('pointerup', {clientX: 50, ...how});
    return [marked, commits];
  };
  onMac(() => {
    assert.deepEqual(drag({ctrlKey: true}), [false, []]);
    assert.deepEqual(drag({}), [true, [290]], 'without the key the divider moves');
  });
  assert.deepEqual(drag({ctrlKey: true}), [true, [290]]);
});

test('a click on a divider without pointer movement does not commit or pin the width', () => {
  const h = makeHandle(), widths = [], commits = [];
  const r = createResizer({handle: h, side: 'right', min: 300, max: 440, initial: 300, onWidth: w => widths.push(w), onCommit: w => commits.push(w), reducedMotion: () => false});
  const initialWrites = widths.length;
  h.fire('pointerdown', {clientX: 500});
  h.fire('pointermove', {clientX: 500});
  h.fire('pointerup', {clientX: 500});
  assert.equal(widths.length, initialWrites, 'a zero-movement click writes no width');
  assert.equal(commits.length, 0, 'a plain click commits nothing');
  assert.equal(r.width, 300);
  assert.ok(!h.classes.has('is-dragging') && !env.classes.has('rz-active'));
  // A real movement in either direction still commits normally.
  h.fire('pointerdown', {clientX: 500}); h.fire('pointermove', {clientX: 480}); h.fire('pointerup', {clientX: 480});
  assert.equal(commits.at(-1), 320);
});

test('release past a limit springs back over 420ms, a new drag starts from the drawn edge, and reduced motion commits at once', () => {
  let now = 1000, nextId = 1;
  const rafs = new Map();
  const realRaf = globalThis.requestAnimationFrame, realCancel = globalThis.cancelAnimationFrame;
  const hadNow = Object.prototype.hasOwnProperty.call(performance, 'now');
  const nowDesc = Object.getOwnPropertyDescriptor(performance, 'now');
  globalThis.requestAnimationFrame = cb => { const id = nextId++; rafs.set(id, cb); return id; };
  globalThis.cancelAnimationFrame = id => { rafs.delete(id); };
  Object.defineProperty(performance, 'now', {value: () => now, configurable: true});
  try {
   const h = makeHandle(), widths = [], commits = [];
   const r = createResizer({handle: h, side: 'left', min: 200, max: 360, initial: 360, onWidth: w => widths.push(w), onCommit: w => commits.push(w), reducedMotion: () => false});
   h.fire('pointerdown', {clientX: 500});
   h.fire('pointermove', {clientX: 600});
   const overshoot = 360 + rubberBand(100);
   assert.ok(Math.abs(widths.at(-1) - overshoot) < 1e-9);
   h.fire('pointerup', {clientX: 600});
   assert.equal(commits.length, 0, 'spring back commits only when it settles');
   assert.equal(rafs.size, 1);
   assert.equal(r.width, 360);
   now = 1050;
   const first = [...rafs.values()][0]; rafs.clear(); first(now);
   const drawn = widths.at(-1);
   assert.ok(drawn > 360 && drawn < overshoot, 'the spring is still on its way back');
   assert.equal(rafs.size, 1);

   // A new drag during the spring cancels it and starts from where the edge is drawn, not from 360.
   h.fire('pointerdown', {clientX: 700});
   assert.equal(rafs.size, 0, 'the spring was cancelled');
   h.fire('pointermove', {clientX: 670});
   assert.ok(Math.abs(widths.at(-1) - (drawn - 30)) < 1e-9, 'the new drag starts from the drawn edge');
   assert.ok(widths.at(-1) > 335);
   h.fire('pointerup', {clientX: 670});
   assert.equal(commits.length, 1);
   assert.ok(Math.abs(commits[0] - (drawn - 30)) < 1e-9, 'an in-range release commits the new width');

   // A release past a limit settles naturally at the limit and commits it.
   const h2 = makeHandle(), commits2 = [];
   const r2 = createResizer({handle: h2, side: 'left', min: 200, max: 360, initial: 360, onWidth() {}, onCommit: w => commits2.push(w), reducedMotion: () => false});
   h2.fire('pointerdown', {clientX: 500});
   h2.fire('pointermove', {clientX: 700});
   h2.fire('pointerup', {clientX: 700});
   assert.equal(rafs.size, 1);
   now += 1000;
   const settle = [...rafs.values()][0]; rafs.clear(); settle(now);
   assert.equal(rafs.size, 0);
   assert.equal(r2.width, 360);
   assert.deepEqual(commits2, [360]);
  } finally {
   globalThis.requestAnimationFrame = realRaf; globalThis.cancelAnimationFrame = realCancel;
   if (hadNow) Object.defineProperty(performance, 'now', nowDesc); else delete performance.now;
  }

  // Reduced motion release snaps immediately and schedules no frame.
  const h3 = makeHandle(), commits3 = [], rafs3 = [];
  const savedRaf = globalThis.requestAnimationFrame;
  globalThis.requestAnimationFrame = cb => { rafs3.push(cb); return 99; };
  try {
   const r3 = createResizer({handle: h3, side: 'left', min: 200, max: 360, initial: 360, onWidth() {}, onCommit: w => commits3.push(w), reducedMotion: () => true});
   h3.fire('pointerdown', {clientX: 500});
   h3.fire('pointermove', {clientX: 650});
   h3.fire('pointerup', {clientX: 650});
   assert.equal(rafs3.length, 0);
   assert.equal(r3.width, 360);
   assert.deepEqual(commits3, [360]);
  } finally { globalThis.requestAnimationFrame = savedRaf; }
});

test('initShellResize keeps responsive defaults until dragged, then writes CSS vars and persists the widths', () => {
  const realGCS = globalThis.getComputedStyle;
  const vars = {'--sidebar': '240px', '--np': '300px', '--ui-zoom': '1'};
  globalThis.getComputedStyle = () => ({paddingLeft: '40px', getPropertyValue: name => vars[name] || ''});
  const root = document.documentElement, writes = {};
  const origSet = root.style.setProperty;
  root.style.setProperty = (k, v) => { writes[k] = String(v); };
  const oldSide = store.sidebarWidth, oldPanel = store.panelWidth;
  const lh = Object.assign(env.el('#left-handle'), makeHandle());
  const rh = Object.assign(env.el('#right-handle'), makeHandle());
  delete store.sidebarWidth; delete store.panelWidth;
  let first;
  try {
   first = initShellResize();
   assert.equal(lh.attrs['aria-valuemin'], '200'); assert.equal(lh.attrs['aria-valuemax'], '360'); assert.equal(lh.attrs['aria-valuenow'], '240');
   assert.equal(rh.attrs['aria-valuemin'], '300'); assert.equal(rh.attrs['aria-valuemax'], '440'); assert.equal(rh.attrs['aria-valuenow'], '300', 'the <=1440px CSS default is used before a drag');
   assert.equal(writes['--sidebar'], undefined); assert.equal(writes['--np'], undefined, 'no inline width is written while the CSS default is live');
   // Clicking a divider without dragging leaves the responsive CSS default live and stores no width.
   lh.fire('pointerdown', {clientX: 240}); lh.fire('pointerup', {clientX: 240});
   rh.fire('pointerdown', {clientX: 1066}); rh.fire('pointerup', {clientX: 1066});
   assert.equal(writes['--sidebar'], undefined); assert.equal(writes['--np'], undefined, 'a plain click does not write an inline width');
   assert.equal(store.sidebarWidth, undefined); assert.equal(store.panelWidth, undefined, 'a plain click stores no width');
   assert.equal(lh.attrs['aria-valuenow'], '240'); assert.equal(rh.attrs['aria-valuenow'], '300');
   lh.fire('keydown', {key: 'ArrowRight'});
   assert.equal(lh.attrs['aria-valuenow'], '256'); assert.equal(writes['--sidebar'], '256px'); assert.equal(store.sidebarWidth, 256);
   rh.fire('keydown', {key: 'ArrowLeft'});
   assert.equal(rh.attrs['aria-valuenow'], '316'); assert.equal(writes['--np'], '316px'); assert.equal(store.panelWidth, 316);
   const stored = JSON.parse(localStorage.getItem(KEY));
   assert.equal(stored.sidebarWidth, 256); assert.equal(stored.panelWidth, 316, 'both widths are written by the save path');
   first.destroy(); first = null;

   // Saved widths restore and are written inline so they win over the responsive default.
   for (const k of Object.keys(writes)) delete writes[k];
   store.sidebarWidth = 320; store.panelWidth = 400;
   const second = initShellResize();
   assert.equal(writes['--sidebar'], '320px'); assert.equal(writes['--np'], '400px');
   assert.equal(lh.attrs['aria-valuenow'], '320'); assert.equal(rh.attrs['aria-valuenow'], '400');
   second.destroy();
  } finally {
   if (first) first.destroy();
   globalThis.getComputedStyle = realGCS;
   root.style.setProperty = origSet;
   if (oldSide === undefined) delete store.sidebarWidth; else store.sidebarWidth = oldSide;
   if (oldPanel === undefined) delete store.panelWidth; else store.panelWidth = oldPanel;
  }
});

test('appearance zoom clamps to 90-120% in 5% steps and fills the logical viewport', () => {
  assert.deepEqual(ZOOM, {min: 90, max: 120, step: 5, default: 100});
  assert.equal(cleanZoom(undefined), 100);
  assert.equal(cleanZoom('bad'), 100);
  assert.equal(cleanZoom(72), 90);
  assert.equal(cleanZoom(135), 120);
  assert.equal(cleanZoom(112), 110);
  assert.equal(cleanZoom(90), 90);
  assert.equal(cleanZoom(120), 120);
  assert.equal(cleanZoom({toString: 1, valueOf: 1}), 100, 'malformed object saved state falls back to 100');
  assert.equal(cleanZoom(null), 100);
  assert.equal(cleanZoom([110]), 100, 'arrays and other objects are not coerced');
  assert.equal(cleanZoom({toString() { throw new Error('toString must not run'); }, valueOf() { throw new Error('valueOf must not run'); }}), 100);
  assert.equal(cleanZoom(Symbol('zoom')), 100);
  assert.equal(zoomFactor(120), 1.2);
  const box = zoomedViewport(110, 1100, 770);
  assert.ok(Math.abs(box.zoom - 1.1) < 1e-12);
  assert.ok(Math.abs(box.width - 1000) < 1e-9);
  assert.ok(Math.abs(box.height - 700) < 1e-9);

  const root = document.documentElement, writes = {};
  const origSet = root.style.setProperty;
  root.style.setProperty = (k, v) => { writes[k] = String(v); };
  const oldW = window.innerWidth, oldH = window.innerHeight, oldZoom = store.settings.zoom;
  window.innerWidth = 1200; window.innerHeight = 800;
  try {
   store.settings.zoom = 110;
   applySettings();
   assert.equal(writes['--ui-zoom'], '1.1');
   assert.ok(Math.abs(parseFloat(writes['--ui-view-w']) - 1200 / 1.1) < 1e-6);
   assert.ok(Math.abs(parseFloat(writes['--ui-view-h']) - 800 / 1.1) < 1e-6);
   store.settings.zoom = 135;
   applySettings();
   assert.equal(writes['--ui-zoom'], '1.2', 'out-of-range stored zoom clamps on apply');
  } finally {
   root.style.setProperty = origSet;
   if (oldW === undefined) delete window.innerWidth; else window.innerWidth = oldW;
   if (oldH === undefined) delete window.innerHeight; else window.innerHeight = oldH;
   store.settings.zoom = oldZoom;
  }
});

test('Appearance renders the zoom control, and steps it in 5% limits', () => {
  const settingsEl = env.el('#settings');
  settingsEl.querySelector = sel => sel === '.sbody' ? {scrollTop: 0} : null;
  const oldZoom = store.settings.zoom;
  try {
   setSetting('zoom', 100);
   const html = sectionHtml('appearance');
   assert.match(html, /id="lbl-zoom">Zoom<\/span>/);
   assert.match(html, /class="kib" data-act="zoomOut" aria-label="Zoom out" data-tip><svg/);
   assert.match(html, /<input type="range" data-set="zoom" min="90" max="120" step="5" value="100" id="zoomRange" aria-labelledby="lbl-zoom">/);
   assert.match(html, /<output class="kval kzoom" id="zoomOut" for="zoomRange">100%<\/output>/);
   assert.match(html, /class="kib" data-act="zoomIn" aria-label="Zoom in" data-tip><svg/);
   assert.equal(nudgeZoom(1), true); assert.equal(store.settings.zoom, 105);
   assert.match(sectionHtml('appearance'), /data-set="zoom"[^>]* value="105"/);
   setSetting('zoom', 125); assert.equal(store.settings.zoom, 120, 'writes clamp to 120');
   assert.match(sectionHtml('appearance'), /data-act="zoomIn" aria-label="Zoom in" data-tip disabled>/);
   assert.equal(nudgeZoom(1), false); assert.equal(store.settings.zoom, 120);
   setSetting('zoom', 70); assert.equal(store.settings.zoom, 90, 'writes clamp to 90');
   assert.match(sectionHtml('appearance'), /data-act="zoomOut" aria-label="Zoom out" data-tip disabled>/);
   assert.equal(nudgeZoom(-1), false); assert.equal(store.settings.zoom, 90);

   setSetting('zoom', 100);
   const out = env.el('#zoomOut');
   const range = {dataset: {set: 'zoom'}, value: '115', min: '90', max: '120', disabled: false, style: {setProperty() {}}};
   rangeSetting(range);
   assert.equal(store.settings.zoom, 115);
   assert.equal(out.textContent, '115%', 'the slider output follows the zoom value');
   for (const value of ['120', '90', '100']) {
    range.value = value;
    rangeSetting(range);
    assert.equal(env.el('[data-act="zoomIn"]').disabled, value === '120');
    assert.equal(env.el('[data-act="zoomOut"]').disabled, value === '90');
   }
  } finally { setSetting('zoom', oldZoom); }
});

test('markPlaying animates the brand while audio plays and only the current song row mark', () => {
  const realQSA = document.querySelectorAll;
  const mk = () => {
   const classes = new Set();
   return {classes, classList: {contains: c => classes.has(c), toggle(c, on) { const v = on === undefined ? !classes.has(c) : !!on; if (v) classes.add(c); else classes.delete(c); return v; }}};
  };
  const row1 = mk(), row2 = mk(); row1.dataset = {song: 's1'}; row2.dataset = {song: 's2'};
  const brand = mk(), m1 = mk(), m2 = mk();
  brand.closest = () => null;
  m1.closest = sel => sel === 'tr[data-song]' ? row1 : null;
  m2.closest = sel => sel === 'tr[data-song]' ? row2 : null;
  document.querySelectorAll = sel => sel === '[data-song]' ? [row1, row2] : sel === '.bn-np' ? [brand, m1, m2] : [];
  const oldCur = S.cur, oldPlaying = S.playing;
  try {
   S.cur = {song: 's1'}; S.playing = true;
   markPlaying();
   assert.ok(row1.classes.has('playing')); assert.ok(!row2.classes.has('playing'));
   assert.ok(brand.classes.has('is-playing'), 'brand bounces while audio plays');
   assert.ok(m1.classes.has('is-playing')); assert.ok(!m2.classes.has('is-playing'), 'only the current row mark bounces');
   S.playing = false;
   markPlaying();
   assert.ok(!brand.classes.has('is-playing')); assert.ok(!m1.classes.has('is-playing'), 'paused holds the still mark');
   assert.ok(row1.classes.has('playing'), 'the current row keeps its playing highlight while paused');
  } finally { document.querySelectorAll = realQSA; S.cur = oldCur; S.playing = oldPlaying; }
});

test('both track tables use the supplied small mark in every row with the number kept alongside it', () => {
  loadLibrary(DEMO);
  const html = shared.trackTable(['c001', 'c002'], {key: 'shell-mark', ids: ['c001', 'c002'], src: null}, {covers: false});
  assert.equal((html.match(/class="bn-np bn-np--s"/g) || []).length, 2);
  for (let i = 0; i < 5; i++) assert.match(html, new RegExp('class="b' + i + '"'));
  assert.match(html, /<span class="num">1<\/span><span class="bn-np bn-np--s"/);
  assert.match(html, /<span class="num">2<\/span><span class="bn-np bn-np--s"/);
  assert.doesNotMatch(html, /class="bars"/);
  const apple = readFileSync(new URL('../../ui/js/views/appleBrowse.js', import.meta.url), 'utf8');
  assert.match(apple, /MARK_SMALL/);
  assert.doesNotMatch(apple, /\bBARS\b/);
});

test('saved widths and zoom are clamped when state is restored', async () => {
  const prev = localStorage.getItem(KEY);
  localStorage.setItem(KEY, JSON.stringify({settings: {zoom: 137, theme: 'dark'}, sidebarWidth: 999, panelWidth: 10}));
  try {
   const fresh = await import('../../ui/js/state.js?clamp=1');
   assert.equal(fresh.store.sidebarWidth, 360);
   assert.equal(fresh.store.panelWidth, 300);
   assert.equal(fresh.store.settings.zoom, 120);
   fresh.store.sidebarWidth = 333; fresh.store.panelWidth = 400;
   fresh.save(); fresh.flushSave();
   const raw = JSON.parse(localStorage.getItem(KEY));
   assert.equal(raw.sidebarWidth, 333); assert.equal(raw.panelWidth, 400);
   // A malformed saved zoom object must restore to 100 without calling toString/valueOf or throwing.
   localStorage.setItem(KEY, JSON.stringify({settings: {zoom: {toString: 1, valueOf: 1}, theme: 'dark'}}));
   const bad = await import('../../ui/js/state.js?clamp=2');
   assert.equal(bad.store.settings.zoom, 100);
  } finally { if (prev !== null) localStorage.setItem(KEY, prev); }
});

test('menus convert zoomed pointer and anchor rectangles to logical CSS positions', () => {
  const menu = env.el('#menu');
  menu.offsetWidth = 208; menu.offsetHeight = 160;
  const oldZoom = store.settings.zoom, oldW = globalThis.innerWidth, oldH = globalThis.innerHeight;
  const button = {left: 120, right: 240, top: 100, bottom: 348, setAttribute() {}, focus() {}};
  button.getBoundingClientRect = () => ({left: button.left, right: button.right, top: button.top, bottom: button.bottom});
  globalThis.innerWidth = 1200; globalThis.innerHeight = 800; // visual viewport pixels
  try {
   store.settings.zoom = 120;
   openMenu(button, [{id: 'next', label: 'Play next'}], {align: 'side', onPick() {}});
   assert.equal(menu.style.left, '0px');
   assert.ok(Math.abs(parseFloat(menu.style.top) - (348 / 1.2 + 7)) < 1e-9, 'side menu sits 7 logical pixels below the logical bottom');
   assert.ok(Math.abs(parseFloat(menu.style.top) * 1.2 - (348 + 8.4)) < 1e-6, 'visually 8.4px below the opener at 120%');
   closeMenu();

   openMenu(null, [{id: 'next', label: 'Play next'}], {at: {x: 100, y: 200}, onPick() {}});
   assert.ok(Math.abs(parseFloat(menu.style.left) * 1.2 - 100) < 1e-6, 'a context menu at visual x=100 opens at visual x=100');
   assert.ok(Math.abs(parseFloat(menu.style.top) * 1.2 - 200) < 1e-6, 'a context menu at visual y=200 opens at visual y=200');
   closeMenu();

   // Right-edge clamping and the flip above the anchor are also computed in the logical viewport.
   button.left = 1100; button.right = 1190; button.top = 700; button.bottom = 760;
   openMenu(button, [{id: 'next', label: 'Play next'}], {onPick() {}});
   const rightVisual = (parseFloat(menu.style.left) + 208) * 1.2;
   assert.ok(rightVisual <= 1200 - 8 * 1.2 + 1e-6, 'menu stays inside the right edge with the 8px logical margin');
   openMenu(button, [{id: 'next', label: 'Play next'}], {at: {x: 100, y: 780}, onPick() {}});
   assert.ok((parseFloat(menu.style.top) + 160) * 1.2 <= 800 - 8 * 1.2 + 1e-6, 'context menu flips above the pointer if it would cross the bottom');
   closeMenu();

   store.settings.zoom = 90;
   globalThis.innerWidth = 900; globalThis.innerHeight = 600;
   button.left = 90; button.right = 180; button.top = 90; button.bottom = 348;
   openMenu(button, [{id: 'next', label: 'Play next'}], {align: 'side', onPick() {}});
   assert.ok(Math.abs(parseFloat(menu.style.top) * 0.9 - (348 + 7 * 0.9)) < 1e-6, 'at 90% the side menu still sits 7 logical pixels below the opener, never over it');
   closeMenu();
   openMenu(null, [{id: 'next', label: 'Play next'}], {at: {x: 100, y: 200}, onPick() {}});
   assert.ok(Math.abs(parseFloat(menu.style.left) * 0.9 - 100) < 1e-6 && Math.abs(parseFloat(menu.style.top) * 0.9 - 200) < 1e-6, 'context menu tracks the pointer at 90% too');
  } finally {
   closeMenu();
   store.settings.zoom = oldZoom;
   if (oldW === undefined) delete globalThis.innerWidth; else globalThis.innerWidth = oldW;
   if (oldH === undefined) delete globalThis.innerHeight; else globalThis.innerHeight = oldH;
  }
});

test('slingshot box insets divide visual rect differences by the zoom factor', () => {
  const oldZoom = store.settings.zoom;
  const rect = (l, t, r, b) => ({left: l, top: t, right: r, bottom: b, width: r - l, height: b - t});
  const row = {getBoundingClientRect: () => rect(19.2, 60, 268.8, 112.8)}; // logical 16..224, 50..94 at 120%
  const side = {getBoundingClientRect: () => rect(0, 0, 288, 1080)};       // logical 0..240, 0..900 at 120%
  const near = (actual, expected, where) => {
   for (const k of ['l', 'r', 't', 'b']) assert.ok(Math.abs(actual[k] - expected[k]) < 1e-9, where + ' ' + k + ': ' + actual[k]);
  };
  try {
   store.settings.zoom = 120;
   near(boxOf(row, side), {l: 16, r: 16, t: 50, b: 806}, '120% logical insets for the overlay CSS vars');
   store.settings.zoom = 90;
   row.getBoundingClientRect = () => rect(14.4, 45, 201.6, 84.6); // logical 16..224, 50..94 at 90%
   side.getBoundingClientRect = () => rect(0, 0, 216, 810);
   near(boxOf(row, side), {l: 16, r: 16, t: 50, b: 806}, '90%');
  } finally { store.settings.zoom = oldZoom; }
});
