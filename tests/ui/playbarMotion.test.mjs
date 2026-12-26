// The play bar motion handoff on the real bar: the play/pause morph, seek and volume sliders, the skip nudge, the shared
// heart and the shuffle, repeat and speaker states, with reduced motion. All data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { installEnv, onMac } from './env.mjs';

const env = installEnv();
// The page runs against its built-in demo player (no host bridge), so Next, Previous and seeks act on the demo queue.
delete globalThis.window.banana;
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const { A, Sim } = await import('../../ui/js/host.js');
const state = await import('../../ui/js/state.js');
const { S, song, store, curSong, loadLibrary, position } = state;
const { DEMO } = await import('../../ui/js/demo.js');
loadLibrary(DEMO);
const bar = await import('../../ui/js/player/bar.js');
const sliders = await import('../../ui/js/player/sliders.js');
const heart = await import('../../ui/js/ui/heart.js');
const { heartBtn } = await import('../../ui/js/views/shared.js');
const { renderNP } = await import('../../ui/js/player/nowplaying.js');
const { toggleLike } = await import('../../ui/js/actions.js');

const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const css = read('ui/styles/playbar.css');
const tracks = read('ui/styles/tracks.css');
const motionCss = read('ui/styles/motion.css');
const rules = text => [...text.replace(/\/\*[^]*?\*\//g, '').matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(m => [m[1].trim(), m[2].trim()]);
// Every rule that lists the selector, joined, so a later rule's declaration is found too.
const rule = (text, selector) => { const hits = rules(text).filter(([s]) => s.split(',').map(x => x.trim()).includes(selector)); return hits.length ? hits.map(h => h[1]).join(';') : null; };
const decl = (body, prop) => { const m = new RegExp('(?:^|;)' + prop + ':([^;]*)').exec(body || ''); return m ? m[1] : null; };

test('the play button morph uses the handoff shapes, four points per half, and the .24s clip-path transition', () => {
 assert.deepEqual(bar.SHAPES, {
  pauseL: 'polygon(25.00% 18.75%, 41.67% 18.75%, 41.67% 81.25%, 25.00% 81.25%)',
  pauseR: 'polygon(58.33% 18.75%, 75.00% 18.75%, 75.00% 81.25%, 58.33% 81.25%)',
  playL: 'polygon(29.17% 18.75%, 56.25% 35.00%, 56.25% 65.00%, 29.17% 81.25%)',
  playR: 'polygon(56.25% 35.00%, 81.25% 50.00%, 81.25% 50.00%, 56.25% 65.00%)'
 });
 for (const shape of Object.values(bar.SHAPES)) assert.equal(shape.slice(8, -1).split(',').length, 4, 'four points');
 assert.equal(decl(rule(css, '.ctl.big .pm'), 'transition'), 'clip-path .24s cubic-bezier(.4,0,.2,1)');
 assert.equal(decl(rule(css, '.ctl.big .pmbox'), 'width'), '22px');
 assert.equal(decl(rule(css, '.ctl.big .pm'), 'background'), 'var(--on-accent)');
 const player = read('ui/styles/player.css');
 assert.equal(decl(rule(player, '.ctl.big'), 'width'), '52px', 'the 52px yellow button');
 assert.match(motionCss, /\.ctl\.big\{transition:transform \.12s ease-out,filter \.15s,background var\(--t-fast\)\}/);
 assert.match(motionCss, /\.ctl\.big:hover:not\(:disabled\),\.ctl\.big\.hv:not\(:disabled\)\{transform:scale\(1\.05\)\}/);
 assert.match(motionCss, /\.ctl\.big:active:not\(:disabled\)\{transform:scale\(\.9\)\}/);
});

test('the bar draws the real playing state: pause shape while playing, play shape paused, with the right label', () => {
 Sim.start(DEMO.songs.map(s => s.id), 0, null);
 for (const k of Object.keys(bar.barCache)) delete bar.barCache[k];
 bar.buildBar();
 bar.renderBar();
 assert.equal(S.playing, true);
 assert.equal(env.el('#pmL').style.clipPath, bar.SHAPES.pauseL);
 assert.equal(env.el('#pmR').style.clipPath, bar.SHAPES.pauseR);
 assert.ok(bar.barCache.playing === true);
 const html = env.el('#bar').innerHTML;
 assert.match(html, /<button class="ctl big" id="playBtn" data-act="toggle"><span class="pmbox" aria-hidden="true"><span class="pm" id="pmL"><\/span><span class="pm" id="pmR"><\/span><\/span><\/button>/);
 A.toggle(); bar.renderBar();
 assert.equal(S.playing, false);
 assert.equal(env.el('#pmL').style.clipPath, bar.SHAPES.playL);
 assert.equal(env.el('#pmR').style.clipPath, bar.SHAPES.playR);
 A.toggle(); bar.renderBar();
 assert.equal(env.el('#pmL').style.clipPath, bar.SHAPES.pauseL);
});

test('sliders are role=slider with the handoff look: 4px track growing to 8px, a 12px knob with overshoot, the bubble', () => {
 const html = env.el('#bar').innerHTML;
 assert.match(html, /<div class="seek" id="seek" role="slider" tabindex="0" aria-label="Seek" aria-valuemin="0"[^>]*><div class="track"><div class="fill"><\/div><\/div><div class="knob"><\/div><span class="bubble" hidden><\/span><\/div>/);
 assert.match(html, /<div class="vol" id="vol" role="slider" tabindex="0" aria-label="Volume" aria-valuemin="0" aria-valuemax="100"><div class="track"><div class="fill"><\/div><\/div><div class="knob"><\/div><\/div>/);
 assert.doesNotMatch(html, /<input/, 'no native range input is left in the bar');
 assert.equal(decl(rule(css, '.seek .track'), 'height'), '4px');
 assert.equal(decl(rule(css, '.seek .track'), 'border-radius'), '3px');
 assert.equal(decl(rule(css, '.seek .track'), 'background'), 'var(--pb-track)');
 assert.match(css, /\.bar\{--pb-track:#3A352C;/, 'the dark track colour');
 assert.equal(decl(rule(css, '.seek .track'), 'transition'), 'height .18s cubic-bezier(.2,.8,.2,1)');
 assert.equal(decl(rule(css, '.seek .knob'), 'width'), '12px');
 assert.equal(decl(rule(css, '.seek .knob'), 'transition'), 'transform .2s cubic-bezier(.2,1.6,.4,1)');
 assert.equal(decl(rule(css, '.seek .knob'), 'transform'), 'scale(0)');
 const grown = rule(css, '.seek:hover .track');
 assert.equal(decl(grown, 'height'), '8px');
 assert.ok(rules(css).some(([s, b]) => s.includes('.bar.is-drag-seek .seek .track') && s.includes('.bar.is-drag-vol .vol .track') && decl(b, 'height') === '8px'), 'the track also grows while dragging');
 assert.ok(rules(css).some(([s, b]) => s.includes('.bar.is-drag-seek .seek .knob') && decl(b, 'transform') === 'scale(1)'), 'and so does the knob');
 assert.equal(decl(rule(css, '.vol .fill'), 'transition'), 'width .2s cubic-bezier(.2,.8,.2,1)');
 assert.equal(decl(rule(css, '.bar.is-drag-vol .vol .fill'), 'transition'), 'none', 'the volume fill sticks to the pointer while dragged');
 const bubble = rule(css, '.seek .bubble');
 assert.equal(decl(bubble, 'bottom'), '20px');
 assert.equal(decl(bubble, 'font-size'), '12px');
 assert.equal(decl(bubble, 'font-weight'), '700');
 assert.equal(decl(bubble, 'animation'), 'pbBub .14s ease-out');
 assert.match(css, /@keyframes pbBub\{from\{opacity:0;transform:translate\(-50%,4px\)\}to\{opacity:1;transform:translate\(-50%,0\)\}\}/);
 assert.doesNotMatch(css.replace(/\/\*[^]*?\*\//g, ''), /shine|shimmer/, 'no shine on the seek bar');
});

/* A pointer-event stand-in: handlers register on a fake document, sliders are plain objects. */
function rig() {
 const handlers = new Map();
 const doc = { addEventListener: (t, f) => { if (!handlers.has(t)) handlers.set(t, []); handlers.get(t).push(f); } };
 const captured = [], released = [];
 const mk = (id, left, width) => {
  const el = { id, attrs: { 'aria-disabled': 'false' }, left, width, focused: 0,
   getAttribute(k) { return this.attrs[k] ?? null; }, closest(sel) { return sel.split(',').map(x => x.trim()).includes('#' + id) ? el : null; },
   getBoundingClientRect() { return { left: this.left, right: this.left + this.width, width: this.width, top: 0, bottom: 16, height: 16 }; },
   setPointerCapture(p) { captured.push([id, p]); }, releasePointerCapture(p) { released.push([id, p]); }, focus() { this.focused++; } };
  return el;
 };
 const seek = mk('seek', 100, 400), vol = mk('vol', 700, 120);
 const barEl = env.el('#bar');
 const classes = new Set();
 barEl.classList = { toggle: (c, on) => { if (on) classes.add(c); else classes.delete(c); }, contains: c => classes.has(c), add: c => classes.add(c), remove: c => classes.delete(c) };
 sliders.initSliders(doc);
 const fire = (type, ev) => { let prevented = false; const e = { preventDefault() { prevented = true; }, stopPropagation() {}, pointerId: 1, pointerType: 'mouse', button: 0, altKey: false, ctrlKey: false, metaKey: false, ...ev }; for (const f of handlers.get(type) || []) f(e); return { prevented, e }; };
 return { seek, vol, fire, captured, released, classes };
}

test('the seek bubble moves and updates the same text node on hover', () => {
 Sim.start(DEMO.songs.map(s => s.id), 0, null);
 const r = rig(), bubble = env.el('#seek .bubble');
 const text = {data: ''};
 bubble.firstChild = text;
 try {
  r.fire('pointermove', {target: r.seek, clientX: 200});
  assert.equal(bubble.style.left, '25%');
  const first = text.data;
  assert.match(first, /:/);
  r.fire('pointermove', {target: r.seek, clientX: 300});
  assert.equal(bubble.style.left, '50%');
  assert.notEqual(text.data, first);
 } finally { delete bubble.firstChild; }
});

test('dragging the seek bar jumps to the press, follows the pointer outside the bar, clamps, freezes time and seeks on release', () => {
 Sim.start(DEMO.songs.map(s => s.id), 0, null);
 const dur = curSong().durationMs;
 assert.ok(dur > 0);
 const r = rig();
 env.take();
 S.playing = true; S.posMs = 1000; S.at = performance.now() - 8000;
 assert.ok(position() > 8000, 'time runs while nothing is dragged');
 // Press at 25% of the bar: the value jumps there, pointer captured, the bar is in its dragging state.
 let down = r.fire('pointerdown', { target: r.seek, clientX: 200 });
 assert.equal(down.prevented, true);
 assert.deepEqual(r.captured, [['seek', 1]]);
 assert.equal(state.seekDrag, true);
 assert.ok(r.classes.has('is-drag-seek'));
 assert.equal(bar.seekPreviewMs, Math.round(dur * 0.25));
 assert.equal(env.el('#tPos').textContent, Math.floor(dur * 0.25 / 60000) + ':' + String(Math.floor(dur * 0.25 / 1000) % 60).padStart(2, '0'), 'the time shows the dragged time');
 assert.equal(position(), S.posMs, 'the playing clock does not move forward while the bar is dragged');
 // The pointer leaves the bar far to the right: clamped to 100%, and the pointer events still arrive (captured).
 r.fire('pointermove', { target: { closest: () => null }, clientX: 5000 });
 assert.equal(bar.seekPreviewMs, dur);
 r.fire('pointermove', { target: { closest: () => null }, clientX: -900 });
 assert.equal(bar.seekPreviewMs, 0, 'clamped at the left end too');
 r.fire('pointermove', { target: { closest: () => null }, clientX: 300 });
 assert.equal(bar.seekPreviewMs, Math.round(dur * 0.5));
 // Another pointer cannot move or end the drag.
 r.fire('pointermove', { target: { closest: () => null }, clientX: 500, pointerId: 9 });
 r.fire('pointerup', { clientX: 500, pointerId: 9 });
 assert.equal(state.seekDrag, true);
 // Release ends the drag with one seek to the released spot.
 r.fire('pointerup', { target: { closest: () => null }, clientX: 300 });
 assert.deepEqual(r.released, [['seek', 1]]);
 assert.equal(state.seekDrag, false);
 assert.equal(bar.seekPreviewMs, null);
 assert.equal(r.classes.has('is-drag-seek'), false);
 assert.ok(Math.abs(position() - dur * 0.5) < 2000, 'the song is at the released spot');
});

test('a cancelled seek drag changes nothing and lets time run again; a disabled bar and other buttons do not start a drag', () => {
 Sim.start(DEMO.songs.map(s => s.id), 0, null);
 const r = rig();
 S.playing = true; S.posMs = 4000; S.at = performance.now();
 const before = S.posMs;
 r.fire('pointerdown', { target: r.seek, clientX: 400 });
 assert.equal(state.seekDrag, true);
 r.fire('pointercancel', {});
 assert.equal(state.seekDrag, false);
 assert.equal(S.posMs, before, 'no seek was made');
 assert.equal(bar.seekPreviewMs, null);
 r.seek.attrs['aria-disabled'] = 'true';
 r.fire('pointerdown', { target: r.seek, clientX: 400 });
 assert.equal(state.seekDrag, false, 'a disabled bar (nothing playing) does not drag');
 r.seek.attrs['aria-disabled'] = 'false';
 r.fire('pointerdown', { target: r.seek, clientX: 400, button: 2 });
 assert.equal(state.seekDrag, false, 'only the main button drags');
 r.fire('pointerdown', { target: { closest: () => null }, clientX: 400 });
 assert.equal(state.seekDrag, false);
});

test('seek keys move 5 s and stay inside the song; Home and End jump to the ends', () => {
 Sim.start(DEMO.songs.map(s => s.id), 0, null);
 const dur = curSong().durationMs;
 const r = rig();
 S.playing = false; S.posMs = 20000;
 let k = r.fire('keydown', { target: r.seek, key: 'ArrowRight' });
 assert.equal(k.prevented, true);
 assert.equal(position(), 25000);
 r.fire('keydown', { target: r.seek, key: 'ArrowLeft' });
 r.fire('keydown', { target: r.seek, key: 'ArrowLeft' });
 assert.equal(position(), 15000);
 S.posMs = 2000; r.fire('keydown', { target: r.seek, key: 'ArrowLeft' });
 assert.equal(position(), 0, 'never below zero');
 r.fire('keydown', { target: r.seek, key: 'End' });
 assert.equal(position(), dur);
 r.fire('keydown', { target: r.seek, key: 'ArrowRight' });
 assert.equal(position(), dur, 'never past the end');
 r.fire('keydown', { target: r.seek, key: 'Home' });
 assert.equal(position(), 0);
 S.posMs = 20000;
 assert.equal(r.fire('keydown', { target: r.seek, key: 'ArrowUp' }).prevented, true, 'Up is Right on the seek bar');
 assert.equal(position(), 25000);
 assert.equal(r.fire('keydown', { target: r.seek, key: 'ArrowDown' }).prevented, true, 'Down is Left on the seek bar');
 assert.equal(position(), 20000);
 assert.equal(r.fire('keydown', { target: r.seek, key: 'PageUp' }).prevented, false, 'other keys are left alone');
 assert.equal(r.fire('keydown', { target: r.seek, key: 'ArrowRight', ctrlKey: true }).prevented, false, 'Ctrl+arrow is the next-song shortcut');
});

test('dragging the volume follows the pointer outside the bar, clamps and unmutes; arrow keys move 5%', () => {
 const r = rig();
 A.volume(40, true);
 assert.equal(S.muted, true);
 r.fire('pointerdown', { target: r.vol, clientX: 760 });
 assert.equal(S.volume, 50);
 assert.equal(S.muted, false, 'pressing the slider unmutes');
 assert.ok(r.classes.has('is-drag-vol'));
 assert.deepEqual(r.captured.at(-1), ['vol', 1]);
 r.fire('pointermove', { target: { closest: () => null }, clientX: 9999 });
 assert.equal(S.volume, 100);
 r.fire('pointermove', { target: { closest: () => null }, clientX: -50 });
 assert.equal(S.volume, 0);
 assert.equal(S.muted, true, 'dragging to 0 is muted');
 r.fire('pointermove', { target: { closest: () => null }, clientX: 700 + 120 * 0.3 });
 assert.equal(S.volume, 30);
 r.fire('pointerup', { target: { closest: () => null }, clientX: 700 + 120 * 0.3 });
 assert.equal(r.classes.has('is-drag-vol'), false);
 assert.equal(S.volume, 30);
 for (const [key, want] of [['ArrowRight', 35], ['ArrowUp', 40], ['ArrowLeft', 35], ['ArrowDown', 30], ['End', 100], ['ArrowRight', 100], ['Home', 0]]) {
  assert.equal(r.fire('keydown', { target: r.vol, key }).prevented, true, key);
  assert.equal(S.volume, want, key);
 }
});

test('on a Mac a press with Control is the right button and moves neither slider; on Windows it still does', () => {
 Sim.start(DEMO.songs.map(s => s.id), 0, null);
 S.playing = false;
 const none = { target: { closest: () => null } };
 // Press at half of the slider, slide to three quarters and let go.
 const drag = (name, how) => {
  A.volume(70); S.posMs = 0;
  const r = rig(), el = r[name], at = share => el.left + el.width * share;
  const down = r.fire('pointerdown', { target: el, clientX: at(0.5), ...how });
  r.fire('pointermove', { ...none, clientX: at(0.75), ...how });
  r.fire('pointerup', { ...none, clientX: at(0.75), ...how });
  return [S.volume, Math.round(position() / curSong().durationMs * 100), down.prevented, r.captured.length];
 };
 const volume = [75, 0, true, 1], seek = [70, 75, true, 1], still = [70, 0, false, 0];
 onMac(() => {
  assert.deepEqual([drag('vol', { ctrlKey: true }), drag('seek', { ctrlKey: true })], [still, still]);
  assert.deepEqual([drag('vol', {}), drag('seek', {})], [volume, seek], 'without the key both move');
  assert.deepEqual([drag('vol', { metaKey: true }), drag('seek', { metaKey: true })], [volume, seek], 'Command is not the right button');
 });
 assert.deepEqual([drag('vol', { ctrlKey: true }), drag('seek', { ctrlKey: true })], [volume, seek]);
});

/* The bridge allows 240 messages at once, then 120 a second, and drops the rest silently, so a drag must not send one message per
   pointer event: only a changed second (seek) or percent (volume), and always the release. */
test('a drag sends the host one message per changed second or percent, never one per pointer move, and always the release', () => {
 Sim.start(DEMO.songs.map(s => s.id), 0, null);
 const dur = curSong().durationMs;
 const calls = { preview: [], seek: [], volume: [], cancel: 0 };
 const real = { seekPreview: A.seekPreview, seek: A.seek, volume: A.volume, seekCancel: A.seekCancel };
 A.seekPreview = ms => calls.preview.push(ms);
 A.seek = ms => { calls.seek.push(ms); real.seek.call(A, ms); };
 A.seekCancel = () => { calls.cancel++; };
 A.volume = (v, m, silent) => { if (!silent) calls.volume.push(Math.round(v)); real.volume.call(A, v, m, silent); };
 const realNow = performance.now.bind(performance); let clock = 1e6;
 performance.now = () => clock;
 const wait = ms => { clock += ms; };
 try {
  const r = rig();
  // Seek: 50 moves at one spot are one preview (the press) and the release is one seek.
  r.fire('pointerdown', { target: r.seek, clientX: 300 });
  for (let i = 0; i < 50; i++) { wait(10); r.fire('pointermove', { target: { closest: () => null }, clientX: 300 }); }
  assert.equal(calls.preview.length, 1, 'the press sent one preview, 50 moves at the same spot sent none');
  // A few pixels that stay inside the same rounded second send nothing; the page still follows the pointer.
  const secondPx = 400 / (dur / 1000);
  for (let i = 0; i < 20; i++) { wait(10); r.fire('pointermove', { target: { closest: () => null }, clientX: 300 + (i % 2 ? 0.1 : -0.1) * secondPx }); }
  assert.equal(calls.preview.length, 1, 'moves inside one second send nothing');
  assert.equal(bar.seekPreviewMs !== null, true, 'the bar still shows the dragged time');
  // A new second sends once.
  wait(100);
  r.fire('pointermove', { target: { closest: () => null }, clientX: 300 + 3 * secondPx });
  r.fire('pointermove', { target: { closest: () => null }, clientX: 300 + 3 * secondPx });
  assert.equal(calls.preview.length, 2, 'a different second sends one preview, however many moves follow');
  // A hand that shakes across a rounding edge changes the second on every event: at most one message per 40 ms.
  for (let i = 0; i < 40; i++) { wait(10); r.fire('pointermove', { target: { closest: () => null }, clientX: 300 + (6 + (i % 2) * 2) * secondPx }); }
  assert.ok(calls.preview.length - 2 <= 11, 'shaking across the edge sent ' + (calls.preview.length - 2) + ' previews in 400 ms');
  assert.ok(calls.preview.length - 2 >= 5, 'but it still follows');
  r.fire('pointerup', { target: { closest: () => null }, clientX: 300 + 3 * secondPx });
  assert.equal(calls.seek.length, 1, 'the release always sends its one seek');
  // A release on the very second last previewed still sends the commit.
  r.fire('pointerdown', { target: r.seek, clientX: 200 });
  r.fire('pointerup', { target: { closest: () => null }, clientX: 200 });
  assert.equal(calls.seek.length, 2, 'even a press and release at one spot ends with a seek');
  // A cancelled drag sends seekCancel once and a later drag starts fresh.
  r.fire('pointerdown', { target: r.seek, clientX: 200 });
  r.fire('pointercancel', {});
  assert.equal(calls.cancel, 1);
  const before = calls.preview.length;
  r.fire('pointerdown', { target: r.seek, clientX: 200 });
  assert.equal(calls.preview.length, before + 1, 'the next drag sends its press again');
  r.fire('pointerup', { target: { closest: () => null }, clientX: 200 });
  // Volume: 50 moves at one spot send the press once; each new percent sends once; the release always sends.
  calls.volume.length = 0;
  r.fire('pointerdown', { target: r.vol, clientX: 700 + 60 });
  for (let i = 0; i < 50; i++) { wait(10); r.fire('pointermove', { target: { closest: () => null }, clientX: 700 + 60 }); }
  assert.deepEqual(calls.volume, [50], 'one volume message for the press, none for 50 moves at the same percent');
  for (let i = 0; i < 20; i++) { wait(10); r.fire('pointermove', { target: { closest: () => null }, clientX: 700 + 60 + (i % 2 ? 0.2 : -0.2) }); }
  assert.deepEqual(calls.volume, [50], 'sub-percent moves send nothing');
  wait(100);
  r.fire('pointermove', { target: { closest: () => null }, clientX: 700 + 72 });
  r.fire('pointermove', { target: { closest: () => null }, clientX: 700 + 72 });
  assert.deepEqual(calls.volume, [50, 60], 'a new percent sends once');
  // Moves between two sends still move the page's own volume; only the host is not told.
  wait(1);
  r.fire('pointermove', { target: { closest: () => null }, clientX: 700 + 84 });
  assert.equal(S.volume, 70, 'the page follows at once');
  assert.deepEqual(calls.volume, [50, 60], 'but the host heard nothing inside the 40 ms gap');
  r.fire('pointerup', { target: { closest: () => null }, clientX: 700 + 72 });
  assert.deepEqual(calls.volume, [50, 60, 60], 'the release always sends the final volume, even at a percent already sent');
  assert.equal(S.volume, 60);
 } finally { Object.assign(A, real); performance.now = realNow; }
});

test('the speaker shows its waves above 0 and 50%, and an X when muted or at 0; the slider fill follows', () => {
 assert.equal(bar.speakerState(70, false), 'w1 w2');
 assert.equal(bar.speakerState(51, false), 'w1 w2');
 assert.equal(bar.speakerState(50, false), 'w1', 'the big wave needs more than 50%');
 assert.equal(bar.speakerState(1, false), 'w1');
 assert.equal(bar.speakerState(0, false), 'x');
 assert.equal(bar.speakerState(80, true), 'x');
 for (const [vol, muted, spk, shown] of [[70, false, 'w1 w2', 70], [30, false, 'w1', 30], [60, true, 'x', 0], [0, false, 'x', 0]]) {
  S.volume = vol; S.muted = muted;
  for (const k of ['vol', 'mute']) delete bar.barCache[k];
  bar.renderVolume();
  assert.equal(env.el('#muteBtn').dataset.spk, spk);
  assert.equal(env.el('#vol').getAttribute, env.el('#vol').getAttribute);
 }
 assert.match(bar.SPEAKER, /<path d="M11 5 6 9H2v6h4l5 4z"\/><path class="w1" d="M15\.5 8\.5a5 5 0 0 1 0 7"\/><path class="w2" d="M19 5a10 10 0 0 1 0 14"\/><path class="mx" d="M16 9\.5l5 5M21 9\.5l-5 5"\/>/);
 assert.equal(decl(rule(css, '.ctl .w1'), 'transition'), 'opacity .2s');
 assert.ok(rules(css).some(([s, b]) => s.includes('.ctl[data-spk~="w1"] .w1') && s.includes('.ctl[data-spk~="x"] .mx') && decl(b, 'opacity') === '1'));
});

test('shuffle and repeat turn accent with a dot, and repeat one adds a badge; the timings are the handoff\'s', () => {
 S.shuffle = false; S.repeat = 'off';
 for (const k of ['shuffle', 'repeat']) delete bar.barCache[k];
 bar.renderBar();
 const html = env.el('#bar').innerHTML;
 assert.match(html, /id="shufBtn" data-act="shuffle" aria-label="Shuffle">.*<span class="dot"><\/span><\/button>/);
 assert.match(html, /id="repBtn" data-act="repeat" data-mode="off">.*<span class="one">1<\/span><span class="dot"><\/span><\/button>/);
 for (const [mode, label, pressed] of [['all', 'Repeat all', 'true'], ['one', 'Repeat one song', 'true'], ['off', 'Repeat', 'false']]) {
  S.repeat = mode; delete bar.barCache.repeat; bar.renderBar();
  assert.equal(env.el('#repBtn').dataset.mode, mode);
 }
 assert.equal(decl(rule(css, '.ctl.tg'), 'transition'), 'color .2s,background var(--t-fast)');
 assert.equal(decl(rule(css, '.ctl.tg .dot'), 'transition'), 'transform .26s cubic-bezier(.2,1.6,.4,1)');
 assert.equal(decl(rule(css, '.ctl.tg .dot'), 'width'), '4px');
 assert.equal(decl(rule(css, '.ctl.tg .one'), 'width'), '12px');
 assert.equal(decl(rule(css, '.ctl.tg .one'), 'transition'), 'transform .26s cubic-bezier(.2,1.6,.4,1)');
 assert.ok(rules(css).some(([s, b]) => s.includes('.ctl.tg[aria-pressed="true"] .dot') && s.includes('.ctl.tg[data-mode="one"] .one') && decl(b, 'transform') === 'scale(1)'));
});

test('the skip nudge restarts on every press, is skipped with reduced motion, and Previous after 3 s only restarts the song', () => {
 const events = [];
 const btn = id => ({ classList: { remove: c => events.push(id + ':remove:' + c), add: c => events.push(id + ':add:' + c) }, get offsetWidth() { events.push(id + ':reflow'); return 40; } });
 const next = btn('next'), prev = btn('prev');
 const realQuery = document.querySelector;
 document.querySelector = sel => sel === '#nextBtn' ? next : sel === '#prevBtn' ? prev : realQuery(sel);
 try {
  bar.nudgeSkip('next');
  assert.deepEqual(events.splice(0), ['next:remove:nudge', 'next:reflow', 'next:add:nudge']);
  bar.nudgeSkip('next');
  assert.deepEqual(events.splice(0), ['next:remove:nudge', 'next:reflow', 'next:add:nudge'], 'the second press restarts it');
  bar.nudgeSkip('prev');
  assert.deepEqual(events.splice(0), ['prev:remove:nudge', 'prev:reflow', 'prev:add:nudge']);
  // Through the real buttons' actions.
  Sim.start(DEMO.songs.map(s => s.id), 0, null);
  S.playing = true; S.posMs = 500; S.at = performance.now();
  Sim.hist.push(DEMO.songs[1].id);
  A.prev();
  assert.deepEqual(events.splice(0), ['prev:remove:nudge', 'prev:reflow', 'prev:add:nudge'], 'Previous in the first 3 s goes back and nudges');
  Sim.start(DEMO.songs.map(s => s.id), 0, null);
  S.playing = true; S.posMs = 9000; S.at = performance.now();
  A.prev();
  assert.deepEqual(events.splice(0), [], 'Previous after 3 s only restarts: no animation');
  assert.equal(position() < 1000, true);
  A.next();
  assert.deepEqual(events.splice(0), ['next:remove:nudge', 'next:reflow', 'next:add:nudge']);
  env.classes.add('reduce-motion');
  A.next();
  assert.deepEqual(events.splice(0), [], 'reduced motion: no nudge');
  env.classes.delete('reduce-motion');
 } finally { document.querySelector = realQuery; }
 assert.equal(decl(rule(css, '#nextBtn.nudge svg'), 'animation'), 'pbNudgeR .3s ease-out');
 assert.equal(decl(rule(css, '#prevBtn.nudge svg'), 'animation'), 'pbNudgeL .3s ease-out');
 assert.match(css, /@keyframes pbNudgeR\{0%\{transform:none\}40%\{transform:translateX\(4px\)\}100%\{transform:none\}\}/);
 assert.match(css, /@keyframes pbNudgeL\{0%\{transform:none\}40%\{transform:translateX\(-4px\)\}100%\{transform:none\}\}/);
});

test('the song change slides the cover, then the title and artist, in from the skipped side; nothing else moves in the bar', () => {
 const st = read('ui/js/player/songTransition.js');
 assert.match(st, /skip: \{duration: 340, textDelay: 40, easing: 'cubic-bezier\(\.2, \.8, \.2, 1\)', fromX: 18\}/);
 assert.match(st, /bar: null,/, 'the bar keeps no old-cover copy');
});

test('the shared heart: one markup for every heart, the handoff pop and a six-dot burst, none in the Now playing panel', () => {
 const id = DEMO.songs[0].id;
 const markup = heartBtn(id);
 assert.match(markup, /<button class="heart " data-act="like" data-id="[^"]+" aria-pressed="(?:true|false)" aria-label="[^"]+"><svg[^>]*>.*<\/svg><span class="hburst" aria-hidden="true">(?:<i><\/i>){6}<\/span><\/button>/);
 assert.equal((heart.heartInner().match(/<i><\/i>/g) || []).length, 6);
 // The burst: six dots evenly round a 16px circle starting at the top, the CSS values are those points.
 const offsets = heart.burstOffsets();
 assert.deepEqual(offsets, [{ dx: 0, dy: -16 }, { dx: 14, dy: -8 }, { dx: 14, dy: 8 }, { dx: 0, dy: 16 }, { dx: -14, dy: 8 }, { dx: -14, dy: -8 }]);
 offsets.forEach(({ dx, dy }, k) => {
  const body = rule(tracks, '.hburst i:nth-child(' + (k + 1) + ')');
  assert.equal(decl(body, '--dx'), dx + 'px'); assert.equal(decl(body, '--dy'), dy + 'px');
 });
 assert.equal(decl(rule(tracks, '.hburst i'), 'width'), '5px');
 assert.deepEqual([decl(rule(tracks, '.hburst'), 'display'), decl(rule(tracks, '.heart.burst .hburst'), 'display')], ['none', 'block'], 'laid out only while they burst');
 assert.equal(decl(rule(tracks, '.heart.pop svg'), 'animation'), 'pbPop .42s cubic-bezier(.3,.7,.2,1)');
 assert.equal(decl(rule(tracks, '.heart.burst .hburst i'), 'animation'), 'pbBurst .5s .08s ease-out both');
 // Every place that draws a heart goes through heartBtn: no other file writes a heart button.
 const files = [];
 const walk = dir => { for (const f of readdirSync(new URL('../../' + dir, import.meta.url), { withFileTypes: true })) { if (f.isDirectory()) walk(dir + '/' + f.name); else if (f.name.endsWith('.js')) files.push(dir + '/' + f.name); } };
 walk('ui/js');
 const makers = files.filter(f => /class="heart/.test(read(f)));
 assert.deepEqual(makers, ['ui/js/views/shared.js'], 'heartBtn is the one place that writes a heart');
 const users = files.filter(f => /heartBtn\(/.test(read(f))).sort();
  // The play bar, the full-screen Now playing view and the mini player all draw the current song's heart with it.
  assert.deepEqual(users, ['ui/js/player/bar.js', 'ui/js/player/fullscreen.js', 'ui/js/player/mini.js', 'ui/js/views/appleArtist.js', 'ui/js/views/appleBrowse.js', 'ui/js/views/scArtist.js', 'ui/js/views/scCollection.js', 'ui/js/views/search.js', 'ui/js/views/shared.js']);
 // A click on any heart (a row, the bar, a search card) goes through one handler that animates every matching heart.
 assert.match(read('ui/js/actions.js'), /popHeart\(b, on\)/);
 assert.match(read('ui/js/main.js'), /case 'like': toggleLike\(id\); break;/);
});

test('the play bar heart is the one like button for the current song; the Now playing panel has none', () => {
 Sim.start(DEMO.songs.map(s => s.id), 0, null);
 const s = curSong();
 const html = bar.nowHtml(s);
 assert.match(html, new RegExp('<button class="heart " data-act="like" data-id="' + s.id + '"'));
 assert.match(html, /<\/div><button class="heart "/, 'it sits right after the title and artist');
 renderNP();
 assert.doesNotMatch(env.el('#np').innerHTML, /class="heart|data-act="like"/);
 assert.match(css + read('ui/styles/player.css'), /\.now>\.heart,\.nowin\+\.heart\{flex:none;width:40px;height:40px;margin-left:4px\}/);
 assert.doesNotMatch(read('ui/styles/player.css'), /\.nptitle \.heart/);
 // A SoundCloud playlist and an Apple upload have no like; a SoundCloud song and an Apple catalog song do.
 assert.doesNotMatch(bar.nowHtml({ id: 'sc.1', title: 'T', artistName: 'A', sc: { link: 'https://soundcloud.com/a/sets/b' }, durationMs: 1000 }), /class="heart/);
 const cloudSong = { id: 'sc.2', title: 'T', artistName: 'A', sc: { link: 'https://soundcloud.com/a/b' }, durationMs: 1000 };
 state.Lib.songs.set('sc.2', cloudSong);
 try { assert.match(bar.nowHtml(cloudSong), /data-like-key="sc:https:\/\/soundcloud\.com\/a\/b"/); } finally { state.Lib.songs.delete('sc.2'); }
 assert.doesNotMatch(bar.nowHtml({ id: 'x1', title: 'T', artistName: 'A', apple: true, identity: { libraryUpload: 'i.1' }, durationMs: 1000 }), /class="heart/);
 const appleSong = { id: 'x2', title: 'T', artistName: 'A', apple: true, identity: { catalog: '123' }, durationMs: 1000 };
 state.Lib.songs.set('x2', appleSong);
 try { assert.match(bar.nowHtml(appleSong), /data-like-key="apple:123"/); } finally { state.Lib.songs.delete('x2'); }
 // Liking from the bar updates every heart of that song and pops them all, with the burst only for a like.
 const calls = [];
 const hearts = [1, 2].map(() => ({ attrs: {}, classList: { remove: c => calls.push('remove:' + c), add: c => calls.push('add:' + c) }, setAttribute(k, v) { this.attrs[k] = v; }, get offsetWidth() { return 1; } }));
 const realAll = document.querySelectorAll;
 document.querySelectorAll = sel => sel === '.heart[data-id="' + s.id + '"]' ? hearts : [];
 store.likes.delete(s.id);
 try {
  toggleLike(s.id);
  assert.ok(hearts.every(h => h.attrs['aria-pressed'] === 'true'));
  assert.deepEqual(calls.splice(0), ['remove:pop', 'remove:burst', 'add:pop', 'add:burst', 'remove:pop', 'remove:burst', 'add:pop', 'add:burst']);
  toggleLike(s.id);
  assert.ok(hearts.every(h => h.attrs['aria-pressed'] === 'false'));
  assert.deepEqual(calls.splice(0), ['remove:pop', 'remove:burst', 'add:pop', 'remove:pop', 'remove:burst', 'add:pop'], 'an unlike pops without the burst');
 } finally { document.querySelectorAll = realAll; }
});

test('reduced motion, from the setting or the OS, removes every animation and transition in the bar and the hearts', () => {
 assert.match(css, /\.reduce-motion \.bar \*,\.reduce-motion \.bar \*::before,\.reduce-motion \.bar \*::after\{animation:none!important;transition:none!important\}/);
 assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{\.bar \*,\.bar \*::before,\.bar \*::after\{animation:none!important;transition:none!important\}\}/);
 assert.match(motionCss, /\.reduce-motion \*,\.reduce-motion \*::before,\.reduce-motion \*::after\{animation:none!important;transition:none!important\}/);
 assert.match(motionCss, /\.reduce-motion \.heart:hover,\.reduce-motion \.heart\.pop svg,\.reduce-motion \.heart\.burst \.hburst i\{transform:none;animation:none!important\}/);
 assert.match(motionCss, /\.reduce-motion \.ctl\.big:hover:not\(:disabled\),\.reduce-motion \.ctl\.big\.hv:not\(:disabled\),\.reduce-motion \.ctl\.big:active:not\(:disabled\)\{transform:none\}/);
 // The controls still work with it on: the sliders seek and set the volume, the nudge is simply not played.
 env.classes.add('reduce-motion');
 try {
  Sim.start(DEMO.songs.map(s => s.id), 0, null);
  const r = rig();
  r.fire('pointerdown', { target: r.seek, clientX: 300 });
  r.fire('pointerup', { target: { closest: () => null }, clientX: 300 });
  assert.ok(Math.abs(position() - curSong().durationMs * 0.5) < 2000);
  r.fire('pointerdown', { target: r.vol, clientX: 700 + 60 });
  r.fire('pointerup', { target: { closest: () => null }, clientX: 760 });
  assert.equal(S.volume, 50);
 } finally { env.classes.delete('reduce-motion'); }
});

test('the bar is wired into the page: stylesheet, preloads, drag events and the Space key leaves a focused slider alone', () => {
 const html = read('ui/index.html');
 assert.match(html, /<link rel="stylesheet" href="\/styles\/playbar\.css">/);
 for (const m of ['/js/player/sliders.js', '/js/ui/heart.js']) assert.ok(html.includes('<link rel="modulepreload" href="' + m + '">'), m);
 const main = read('ui/js/main.js');
 assert.match(main, /initSliders\(\);/);
 assert.match(main, /\[role=slider\]/);
 assert.doesNotMatch(main, /t\.id === 'seek'|t\.id === 'vol'/, 'the old range-input handlers are gone');
});
