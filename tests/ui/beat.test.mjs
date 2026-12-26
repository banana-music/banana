// The one beat for everything that keeps moving (ui/js/beat.js), on a made-up screen.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installScreen} from './screen.mjs';

const screen = installScreen(), run = screen.run;
test.after(() => screen.remove());
const {move, moves, rest} = await import('../../ui/js/beat.js');

const mover = every => { const f = at => { f.at.push(at); return every; }; f.at = []; return f; };
const clear = (...all) => { all.forEach(rest); assert.equal(screen.waiting, 0, 'nothing is asked for once all rest'); };

test('a mover gets its turns, and the frames in between cost the page nothing', () => {
 for (const [hz, low, high] of [[180, 24, 27], [144, 23, 25], [120, 23, 25], [60, 28, 31]]) {
  const mark = mover(40);
  move(mark);
  // The screen's pace is found out again every few seconds.
  run(6000, hz);
  mark.at.length = 0; screen.turns = 0;
  run(2000, hz);
  const each = mark.at.length / 2;
  assert.ok(each >= low && each <= high, hz + ' frames a second: ' + each + ' turns');
  assert.ok(screen.turns <= mark.at.length + 2, hz + ': ' + screen.turns + ' frames for ' + mark.at.length + ' turns');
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
 assert.equal(screen.waiting, 0);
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

test('a mover that fails rests alone, its error is reported, and it can be asked again', () => {
 const mark = mover(40), broken = () => { throw new Error('made up'); };
 move(mark); move(broken);
 assert.throws(() => run(1000, 60), /made up/);
 assert.deepEqual([moves(mark), moves(broken)], [true, false]);
 mark.at.length = 0;
 run(1000, 60);
 assert.ok(mark.at.length > 15, mark.at.length + ' turns');
 move(broken);
 assert.equal(moves(broken), true);
 assert.throws(() => run(1000, 60), /made up/);
 clear(mark);
});

test('a frame that comes too soon is passed over, so the turns stay even while the browser is busy', () => {
 const words = mover(15.5), slow = mover(40);
 move(slow); move(words);
 run(6000, 180, {busy: true});
 words.at.length = slow.at.length = 0;
 run(2000, 180, {busy: true});
 assert.ok(Math.abs(words.at.length - 120) <= 1, words.at.length + ' turns');
 const gaps = words.at.slice(1).map((t, k) => Math.round((t - words.at[k]) * 180 / 1000));
 assert.deepEqual([...new Set(gaps)], [3], 'every third frame');
 assert.ok(slow.at.length >= 38 && slow.at.length <= 61, slow.at.length + ' turns of the slow one');
 clear(words, slow);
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
