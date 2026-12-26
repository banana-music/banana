// The one beat for everything that keeps moving (ui/js/beat.js), on a made-up screen: frames come at its own pace, timers when due.
import test from 'node:test';
import assert from 'node:assert/strict';

let now = 0, frames = new Map(), timers = new Map(), id = 0, turns = 0;
globalThis.requestAnimationFrame = f => { frames.set(++id, f); return id; };
globalThis.cancelAnimationFrame = k => { frames.delete(k); };
const real = {performance: performance.now, set: globalThis.setTimeout, clear: globalThis.clearTimeout};
performance.now = () => now;
globalThis.setTimeout = (f, ms) => { timers.set(++id, {f, at: now + Math.max(0, Math.trunc(ms))}); return id; };
globalThis.clearTimeout = k => { timers.delete(k); };
test.after(() => { performance.now = real.performance; globalThis.setTimeout = real.set; globalThis.clearTimeout = real.clear; });
const {move, rest} = await import('../../ui/js/beat.js');

/* Lets the screen run for `ms`. `turns` counts the frames the page asked for: each of them costs. */
function run(ms, hz) {
 const every = 1000 / hz, end = now + ms;
 for (let k = Math.floor(now / every + 1e-6) + 1; k * every <= end; k++) {
  const vsync = k * every;
  for (const [key, t] of [...timers].sort((a, b) => a[1].at - b[1].at)) if (t.at <= vsync) { timers.delete(key); now = Math.max(now, t.at); t.f(); }
  now = vsync;
  const due = [...frames.values()]; frames = new Map();
  if (due.length) turns++;
  for (const f of due) f(now);
 }
 now = end;
}
const mover = every => { const f = at => { f.at.push(at); return every; }; f.at = []; return f; };
const clear = (...all) => { all.forEach(rest); assert.equal(frames.size + timers.size, 0, 'nothing is asked for once all rest'); };

test('a mover gets its turns, and the frames in between cost the page nothing', () => {
 for (const [hz, low, high] of [[180, 24, 27], [144, 23, 25], [120, 23, 25], [60, 28, 31]]) {
  const mark = mover(40);
  move(mark);
  // The screen's pace is found out again every few seconds.
  run(6000, hz);
  mark.at.length = 0; turns = 0;
  run(2000, hz);
  const each = mark.at.length / 2;
  assert.ok(each >= low && each <= high, hz + ' frames a second: ' + each + ' turns');
  assert.ok(turns <= mark.at.length + 2, hz + ': ' + turns + ' frames for ' + mark.at.length + ' turns');
  clear(mark);
 }
});

test('two movers share their frames: the hurried one sets the beat', () => {
 const fast = mover(1000 / 60), slow = mover(40);
 move(slow); move(fast);
 run(6000, 180);
 fast.at.length = slow.at.length = 0;
 run(2000, 180);
 assert.ok(Math.abs(fast.at.length - 120) <= 2, fast.at.length + ' turns');
 const shared = new Set(fast.at);
 assert.ok(slow.at.every(t => shared.has(t)), 'never a frame of its own');
 assert.ok(slow.at.length >= 48 && slow.at.length <= 61, slow.at.length + ' turns');
 // Without the hurried one, the other keeps its own pace.
 rest(fast);
 run(500, 180);
 slow.at.length = 0;
 run(1000, 180);
 assert.ok(slow.at.length >= 24 && slow.at.length <= 27);
 clear(slow);
});

test('a mover that answers nothing rests, and one that is asked again moves in the very next frame', () => {
 let left = 3;
 const fade = at => { fade.at.push(at); return --left ? 100 : 0; };
 fade.at = [];
 move(fade);
 run(1000, 60);
 assert.equal(fade.at.length, 3);
 assert.equal(frames.size + timers.size, 0);
 const mark = mover(500);
 move(mark);
 run(700, 60);
 const before = mark.at.length;
 move(mark);
 run(20, 60);
 assert.equal(mark.at.length, before + 1);
 clear(mark);
});

test('on a slower or a faster screen the beat finds its pace again', () => {
 const words = mover(1000 / 45);
 move(words);
 run(1000, 180);
 // The window moves to a screen with 60 frames a second, and back.
 run(6000, 60); words.at.length = 0;
 run(1000, 60);
 assert.ok(words.at.length >= 58, 'every frame, not every second one: ' + words.at.length);
 run(6000, 180); words.at.length = 0;
 run(1000, 180);
 assert.ok(words.at.length >= 43 && words.at.length <= 47, words.at.length + ' turns');
 clear(words);
});

test('a mover may start or stop another in its turn', () => {
 const other = mover(40), first = at => { first.at.push(at); if (first.at.length === 1) move(other); if (first.at.length === 3) rest(other); return 40; };
 first.at = [];
 move(first);
 run(1000, 60);
 assert.ok(first.at.length > 15, first.at.length + " turns");
 assert.ok(other.at.length >= 1 && other.at.length <= 3, other.at.length + " turns of the other");
 clear(first, other);
});
