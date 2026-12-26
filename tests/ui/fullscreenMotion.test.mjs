// Full screen "Drift and pulse" (design handoff, 21 December): the breath, the wave mark and the glow colour follow the rules of
// the spec, the host's levels are checked before use, and the CSS animates only transform and filter and stops under reduced
// motion. All data here is synthetic. The look itself was checked in a real browser against the spec screens.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';
import { installScreen } from './screen.mjs';

const env = installEnv();
const m = await import('../../ui/js/player/fullscreenMotion.js');
const fs = await import('../../ui/js/player/fullscreen.js');
const { applyMotion } = await import('../../ui/js/motion.js');
const { S, store } = await import('../../ui/js/state.js');
const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');

const run = (step, from, target, ms, frame = 16) => { let v = from; for (let t = frame; t <= ms; t += frame) v = step(v, target, frame); return v; };

test('the breath never goes above brightness 1.06 and takes at least two seconds to rise or fall', () => {
 assert.equal(m.brightnessOf(0), 1);
 assert.equal(m.brightnessOf(1), 1.06);
 assert.equal(m.brightnessOf(5), 1.06, 'clamped');
 assert.equal(m.breathTarget(255), 1);
 assert.equal(m.breathTarget(0), 0);
 assert.ok(run(m.stepBreath, 0, 1, 1000) <= 0.5 + 1e-9, 'half way at most after one second');
 assert.ok(run(m.stepBreath, 0, 1, 1990) < 1, 'not all the way before two seconds');
 assert.ok(run(m.stepBreath, 0, 1, 4000) > 0.95, 'there after a few seconds');
 assert.ok(run(m.stepBreath, 1, 0, 1000) >= 0.5 - 1e-9, 'falls as slowly');
 // A beat is a short jump in loudness: the breath barely moves with it.
 let b = 0.4;
 for (let i = 0; i < 6; i++) b = m.stepBreath(b, i % 2 ? 0 : 1, 16);
 assert.ok(Math.abs(b - 0.4) < 0.05, 'no flash on a beat: ' + b);
 // A long pause between frames cannot jump either.
 assert.ok(m.stepBreath(0, 1, 60_000) <= 0.125 + 1e-9);
});

test('a wave bar stays between 0.45 and 0.9 and never moves faster than the board\'s fastest bar', () => {
 const most = (0.9 - 0.45) / 760 * 16;
 let v = 0.45;
 for (let i = 0; i < 200; i++) {
  const next = m.stepBar(v, i % 7 < 3 ? 2 : -1, 16);
  assert.ok(Math.abs(next - v) <= most + 1e-9, 'step ' + i);
  assert.ok(next >= 0.45 && next <= 0.9);
  v = next;
 }
 assert.ok(run(m.stepBar, 0.45, 0.9, 700) < 0.9, 'not across the range faster than 760 ms');
 const peaks = [];
 const targets = m.bandTargets([255, 0, 128, 200, 30], peaks, 16);
 assert.equal(targets.length, 5);
 for (const t of targets) assert.ok(t >= 0.45 && t <= 0.9, String(t));
 assert.equal(targets[0], 0.9, 'a band at its peak is at the top');
 assert.equal(m.bandTargets([0, 0, 0, 0, 0], [200, 200, 200, 200, 200], 16)[0], 0.45, 'far under its peak it rests');
});

test('the glow is the cover\'s most saturated colour, not its average, and a grey cover keeps the default', () => {
 const px = (r, g, b, n) => Array.from({length: n}, () => [r, g, b, 255]).flat();
 // Mostly navy, with orange, red and a little blue and yellow, like the board's placeholder.
 const cover = Uint8ClampedArray.from([...px(27, 29, 77, 500), ...px(255, 106, 43, 250), ...px(217, 38, 63, 150), ...px(61, 123, 255, 80), ...px(255, 210, 63, 20)]);
 const glow = m.mostSaturated(cover);
 assert.ok(glow, 'a colour');
 const sat = c => (Math.max(...c) - Math.min(...c)) / Math.max(...c);
 assert.ok(sat(glow) > 0.75, 'saturated: ' + glow);
 assert.equal(m.mostSaturated(Uint8ClampedArray.from(px(128, 128, 130, 400))), null, 'grey');
 assert.equal(m.mostSaturated(Uint8ClampedArray.from([...px(128, 128, 128, 1000), ...px(255, 0, 0, 5)])), null, 'a few red pixels are not the cover\'s colour');
 assert.deepEqual(m.paletteGlow(['sunset', '#202020', '#FF6A2B', '#3B2A4A']), [255, 106, 43]);
 assert.equal(m.paletteGlow(['blank', '#2A2620', '#3A352C', '#4A4438']), null);
 assert.deepEqual(m.DEFAULT_GLOW, [255, 210, 63]);
});

test('the host\'s levels are checked, and only a local song on a host that sends them is driven by them', () => {
 assert.deepEqual(m.cleanLevels({rms: 200, bands: [1, 2, 3, 4, 255]}), {rms: 200, bands: [1, 2, 3, 4, 255]});
 for (const bad of [null, 'x', [], {rms: 256, bands: [0, 0, 0, 0, 0]}, {rms: 1.5, bands: [0, 0, 0, 0, 0]}, {rms: 1, bands: [0, 0, 0, 0]}, {rms: 1, bands: [0, 0, 0, 0, -1]}, {rms: 1}])
  assert.equal(m.cleanLevels(bad), null, JSON.stringify(bad));
 const local = {id: 's1', title: 'A'};
 assert.equal(m.liveSong(local), false, 'no levels yet: the board\'s timing');
 m.onAudioLevels({rms: 180, bands: [100, 100, 100, 100, 100]});
 assert.equal(m.liveSong(local), true);
 assert.equal(m.liveSong({...local, apple: {}}), false, 'Apple Music plays in its own player');
 assert.equal(m.liveSong({...local, sc: {}}), false, 'so does SoundCloud');
 assert.equal(m.liveSong({...local, service: 'spotify'}), false);
 m.onAudioLevels(null);
 assert.equal(m.motionState().levels, null);
 assert.equal(m.liveSong(local), true, 'a paused local song rests instead of switching timing');
 assert.match(read('ui/js/host.js'), /case 'audioLevels': onAudioLevels\(m\.payload\); break;/);
 assert.equal(m.motionState().running, false, 'no frame runs while the view is closed');
});

test('the host sends levels only while the view is open, and what one opening heard never drives the next', () => {
 env.take();
 const root = { classList: { toggle() {} }, style: { setProperty() {}, removeProperty() {} }, querySelectorAll: () => [] };
 m.startMotion(root);
 assert.deepEqual(env.take(), [['watchLevels', { on: true }]]);
 m.onAudioLevels({rms: 220, bands: [200, 200, 200, 200, 200]});
 assert.ok(m.motionState().levels);
 m.stopMotion();
 assert.deepEqual(env.take(), [['watchLevels', { on: false }]]);
 assert.equal(m.motionState().levels, null, 'dropped on close');
 m.onAudioLevels({rms: 220, bands: [200, 200, 200, 200, 200]});
 m.startMotion(root);
 assert.equal(m.motionState().levels, null, 'a new opening starts from rest');
 assert.equal(m.motionState().breath, 0);
 env.take();
 // Minimized: the levels stop and what was heard is dropped; shown again, they start again.
 m.onAudioLevels({rms: 220, bands: [200, 200, 200, 200, 200]});
 m.onPageVisibility(true);
 assert.deepEqual(env.take(), [['watchLevels', { on: false }]]);
 assert.equal(m.motionState().levels, null);
 m.onPageVisibility(true);
 assert.deepEqual(env.take(), [], 'said once');
 m.onPageVisibility(false);
 assert.deepEqual(env.take(), [['watchLevels', { on: true }]]);
 m.stopMotion();
 assert.deepEqual(env.take(), [['watchLevels', { on: false }]]);
 m.onPageVisibility(false);
 assert.deepEqual(env.take(), [], 'a closed view asks for nothing');
});

test('the page moves the background and the bars itself, 25 times a second also on a fast screen, and rests when nobody can see them', () => {
 const screen = installScreen();
 try {
  const made = animationName => { let at = 100, state = 'running'; return { animationName, turns: 0, get playState() { return state; }, pause() { state = 'paused'; }, get currentTime() { return at; }, set currentTime(v) { at = v; this.turns++; } }; };
  const drift = made('fsDrift1'), bar = made('fsBar'), other = made('spin');
  const snow = [...read('ui/styles/christmas.css').matchAll(/@keyframes ([\w-]+)/g)].map(([, name]) => made(name));
  const root = { classList: { toggle() {} }, style: { setProperty() {}, removeProperty() {} }, querySelectorAll: () => [], getAnimations: () => [drift, bar, other, ...snow] };
  m.startMotion(root);
  screen.run(6000, 180);
  assert.equal(drift.playState, 'paused', 'the browser no longer moves it in every frame');
  assert.deepEqual(snow.map(s => s.playState), ['paused', 'paused', 'paused'], 'nor the Christmas snow, whose steps would fall between these turns');
  const from = drift.currentTime, turns = drift.turns, began = screen.now;
  screen.run(4000, 180);
  assert.ok(Math.abs(drift.turns - turns - 100) <= 5, 'turns in 4 s: ' + (drift.turns - turns));
  assert.ok(Math.abs(drift.currentTime - from - (screen.now - began)) <= 50, 'it moves by as much as has passed');
  assert.deepEqual([other.playState, other.turns], ['running', 0], 'what belongs to others is left alone');
  // One that begins later, as the bars do after a pause, is taken over from where it is.
  const late = made('fsBreathe');
  root.getAnimations = () => [drift, late];
  screen.run(1000, 180);
  assert.equal(late.playState, 'paused');
  assert.ok(Math.abs(late.currentTime - 1100) <= 50, String(late.currentTime));
  const still = () => { const before = drift.turns; screen.run(1000, 180); return drift.turns === before && screen.waiting === 0; };
  m.onPageVisibility(true);
  assert.ok(still(), 'minimized');
  m.onPageVisibility(false);
  assert.ok(!still(), 'back in sight');
  store.settings.reduceMotion = true; applyMotion();
  assert.ok(still(), 'reduced motion');
  store.settings.reduceMotion = false; applyMotion();
  assert.ok(!still(), 'and back');
  m.stopMotion();
  assert.ok(still(), 'closed');
 } finally { screen.remove(); }
});

test('a local song moves the breath and the bars in the same turns', () => {
 const screen = installScreen(), playing = S.playing;
 try {
  const written = [], bars = Array.from({ length: 5 }, () => ({ style: {} }));
  const root = { classList: { toggle() {} }, style: { setProperty: (name, value) => { if (name === '--fs-b') written.push(+value); }, removeProperty() {} }, querySelectorAll: s => s === '.fs-wave i' ? bars : [] };
  S.playing = true;
  m.startMotion(root);
  m.onAudioLevels({ rms: 255, bands: [255, 200, 150, 100, 50] });
  m.syncMotion({ id: 'made-up' });
  screen.run(1000, 180);
  // The first second also finds out how fast the screen is. From then on it is 25 a second.
  written.length = 0;
  screen.run(2000, 180);
  assert.ok(written.length > 40 && written.length <= 52, 'turns in 2 s: ' + written.length);
  assert.ok(written.every((v, k) => !k || v >= written[k - 1]), 'the breath rises');
  assert.ok(m.motionState().breath > .7);
  assert.match(bars[0].style.transform, /^scaleY\(0\.[89]\d*\)$/);
  m.stopMotion();
 } finally { S.playing = playing; screen.remove(); }
});

test('the markup: three cover copies in one breathing layer, and the wave mark just before the elapsed time', () => {
 const html = fs.shellHtml();
 assert.match(html, /^<div class="fs-bg" aria-hidden="true"><div class="fs-breath"><div class="fs-copy c1"><\/div><div class="fs-copy c2"><\/div><div class="fs-copy c3"><\/div><\/div><\/div>/);
 assert.match(html, /<span class="fs-wave" aria-hidden="true">(<i><\/i>){5}<\/span><span class="tm" data-tpos>/);
 assert.equal(m.COPY_PX, 96, 'copies are drawn from a small cover');
 assert.match(read('ui/index.html'), /<link rel="modulepreload" href="\/js\/player\/fullscreenMotion\.js">/);
});

test('the CSS: the board\'s drift, breath, glow and bars, only transform and filter animate, and reduced motion stops all of it', () => {
 const flat = read('ui/styles/nowplaying-views.css').replace(/\/\*[^]*?\*\//g, '');
 const frames = name => { const i = flat.indexOf('@keyframes ' + name + '{'); assert.ok(i >= 0, name); let depth = 0, j = flat.indexOf('{', i); for (; j < flat.length; j++) { if (flat[j] === '{') depth++; else if (flat[j] === '}' && --depth === 0) break; } return flat.slice(i, j + 1); };
 for (const name of ['fsDrift1', 'fsDrift2', 'fsDrift3', 'fsBreathe', 'fsGlow', 'fsBar']) {
  const props = [...frames(name).matchAll(/([a-z-]+):/g)].map(x => x[1]);
  assert.ok(props.length && props.every(p => p === 'transform' || p === 'filter'), name + ' animates ' + props);
 }
 assert.match(frames('fsBreathe'), /50%\{filter:brightness\(1\.06\)\}/);
 assert.match(frames('fsBar'), /from\{transform:scaleY\(\.45\)\}to\{transform:scaleY\(\.9\)\}/);
 assert.match(flat, /\.fs-old\{position:absolute;inset:0\}/, 'the old picture of a crossfade lies inside the copy');
 assert.match(flat, /\.fs-copy\{[^}]*will-change:transform[^}]*\}/, 'a copy is moved, not drawn again');
 assert.match(flat, /\.fs-art::before,\.fs-oldglow::before\{[^}]*will-change:transform,filter[^}]*\}/, 'and so is the glow');
 assert.match(flat, /\.fs-copy\.c1\{left:-20%;top:-30%;width:90%;filter:blur\(90px\) saturate\(1\.5\);opacity:\.8;animation:fsDrift1 46s ease-in-out infinite alternate\}/);
 assert.match(flat, /\.fs-copy\.c2\{right:-25%;top:-10%;width:85%;filter:blur\(100px\) saturate\(1\.5\);opacity:\.7;transform:rotate\(180deg\) scale\(1\.1\);animation:fsDrift2 58s ease-in-out infinite alternate\}/);
 assert.match(flat, /\.fs-copy\.c3\{left:10%;bottom:-60%;width:100%;filter:blur\(110px\) saturate\(1\.4\);opacity:\.6;transform:rotate\(90deg\);animation:fsDrift3 38s ease-in-out infinite alternate\}/);
 assert.match(flat, /\.fs-breath\{position:absolute;inset:0;animation:fsBreathe 4\.8s ease-in-out infinite\}/);
 assert.match(flat, /\.fs\.fs-live \.fs-breath\{animation:none;filter:brightness\(calc\(1 \+ \.06 \* var\(--fs-b,0\)\)\)\}/, 'a local song drives the same 1 to 1.06');
 assert.match(flat, /\.fs\.fs-paused \.fs-wave i,\.fs\.fs-live \.fs-wave i\{animation:none;transform:scaleY\(\.45\)\}/, 'the bars rest at 0.45 while paused');
 assert.match(flat, /\.reduce-motion \.fs,\.reduce-motion \.fs \*,[^{]*\{animation:none!important;transition:none!important\}/);
 assert.match(flat, /\.reduce-motion \.fs \.fs-breath\{filter:none!important\}/);
 assert.match(flat, /\.reduce-motion \.fs \.fs-wave i\{transform:none!important\}/);
 assert.match(flat, /@media \(prefers-reduced-motion:reduce\)\{\.fs \.fs-breath\{filter:none!important\}/);
});
