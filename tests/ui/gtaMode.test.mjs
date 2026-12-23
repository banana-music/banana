import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createGtaController, isGtaTrack, GTA_TIMING as T} from '../../ui/js/gtaMode.js';

test('GTA VI songs match by album or by trailer title and artist', () => {
  const examples = [
    ['Hot Together', 'The Pointer Sisters', 'Hot Together', true],
    ['Love Is a Long Road (Remastered)', 'Tom Petty', 'Full Moon Fever', true],
    ['Flower in a Hurricane', 'Justice, Tame Impala, SZA & King Gizzard & The Lizard Wizard', 'Single', true],
    ['x', 'y', 'Grand Theft Auto VI (Official Soundtrack)', true],
    ['x', 'y', 'GTA 6 Radio Hits', true],
    ['x', 'y', 'Grand Theft Auto: Vice City', false],
    ['x', 'y', 'Grand Theft Auto V', false],
    ['x', 'y', 'GTA IV', false],
    ['Hot Together', 'A cover band', 'Covers Vol. 2', false],
    ['Lovers Rock', 'TV Girl', 'Who Really Cares', false],
  ];
  for (const [title, artist, album, expected] of examples) {
    assert.equal(isGtaTrack({title, artist, album}), expected, title + ' / ' + album);
  }
  assert.equal(isGtaTrack(null), false);
});

test('a swap finishes before the next one starts, and sweeps stop when it leaves', t => {
  t.mock.timers.enable({apis: ['setTimeout', 'setInterval']});
  let now;
  const mode = createGtaController(s => { now = s; }, {reducedMotion: () => false});
  t.after(() => mode.destroy());
  mode.set(true);
  assert.equal(mode.phase, 'in');
  mode.set(false);
  assert.equal(mode.phase, 'in');
  t.mock.timers.tick(T.inMs);
  assert.equal(mode.phase, 'out');
  t.mock.timers.tick(T.outMs);
  assert.equal(mode.phase, 'off');
  mode.set(true);
  t.mock.timers.tick(T.inMs);
  t.mock.timers.tick(T.firstSweepMs);
  assert.equal(now.sweeping, true);
  mode.set(false);
  assert.equal(now.sweeping, false);
});

test('reduced motion swaps in 200 ms and never sweeps', t => {
  t.mock.timers.enable({apis: ['setTimeout', 'setInterval']});
  let now;
  const mode = createGtaController(s => { now = s; }, {reducedMotion: () => true});
  t.after(() => mode.destroy());
  mode.set(true);
  assert.equal(now.reduced, true);
  t.mock.timers.tick(T.fadeMs);
  assert.equal(mode.phase, 'on');
  t.mock.timers.tick(T.firstSweepMs + T.sweepEveryMs);
  assert.equal(now.sweeping, false);
});
