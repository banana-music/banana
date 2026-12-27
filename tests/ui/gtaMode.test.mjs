import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createGtaController, isGtaTrack, GTA_TIMING as T} from '../../ui/js/gtaMode.js';
import {installEnv, localId, localLibrary} from './env.mjs';

installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const {S, loadLibrary} = await import('../../ui/js/state.js');
const {onPlayerChange, unmountGtaBrand} = await import('../../ui/js/player/nowplaying.js');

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

/* The logo in the sidebar. It keeps what is built into it, and its picture comes when the test says so. */
function sidebarLogo(t) {
  const parts = new Map([['.bn-brand__layer', {}]]), logo = {
    dataset: {}, built: [], come: null,
    querySelector: s => parts.get(s) ?? null,
    appendChild(el) {
      logo.built.push(el.innerHTML);
      parts.set('.bn-gta', el);
      parts.set('.bn-gta__art', {decode: () => new Promise(done => { logo.come = done; })});
    }
  };
  const find = document.querySelector;
  document.querySelector = s => s === '.bn-brand' ? logo : find(s);
  t.after(() => { unmountGtaBrand(); document.querySelector = find; S.cur = null; S.playing = false; });
  loadLibrary(localLibrary([{id: 'al.plain', size: 1, title: 'Plain'}, {id: 'al.gta', size: 1, title: 'Grand Theft Auto VI'}]));
  return logo;
}
const plays = n => { S.cur = {key: 'q' + n, song: localId(n)}; S.playing = true; onPlayerChange(); };

test('no GTA picture is asked for before a GTA VI song plays, and the normal logo stays until it can be drawn', async t => {
  t.mock.timers.enable({apis: ['setTimeout', 'setInterval']});
  const logo = sidebarLogo(t);
  onPlayerChange();
  plays(1);
  assert.deepEqual(logo.built, []);
  plays(2);
  assert.equal(logo.built.length, 1);
  assert.match(logo.built[0], /src="\/img\/gta-logo\.svg"/);
  assert.equal(logo.dataset.gta, 'off');
  await logo.come();
  assert.equal(logo.dataset.gta, 'in');
  plays(2);
  assert.equal(logo.built.length, 1, 'built once');
});

test('a GTA VI song that is skipped before the picture comes leaves the normal logo alone', async t => {
  t.mock.timers.enable({apis: ['setTimeout', 'setInterval']});
  const logo = sidebarLogo(t);
  plays(2);
  plays(1);
  await logo.come();
  assert.equal(logo.dataset.gta, 'off');
  plays(2);
  assert.equal(logo.dataset.gta, 'in', 'the next one needs no wait');
});
