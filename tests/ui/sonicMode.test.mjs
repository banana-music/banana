import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createSonicMode, isSonicTrack, SONIC_TIMING} from '../../ui/js/sonicMode.js';

test('Sonic tracks match title or album using the handoff rules', () => {
  const examples = [
    ['Green Hill Zone', 'Sonic the Hedgehog (Original Soundtrack)', true],
    ['x', 'Sonic Mania Soundtrack', true],
    ['x', 'OST: Sonic Frontiers', true],
    ['Sonic Boom', 'Sonic Nurse', false],
    ['x', 'Hypersonic Soundtrack', false],
    ['Lovers Rock', 'Who Really Cares', false],
    ['Theme from SONIC THE HEDGEHOG', '', true],
    ['Sonic Mania Soundtrack', '', false],
    ['x', 'Sonic Soundtracks', false],
  ];
  for (const [title, album, expected] of examples) {
    assert.equal(isSonicTrack({title, album}), expected, title + ' / ' + album);
  }
  assert.equal(isSonicTrack(null), false);
  assert.equal(isSonicTrack({artist: 'Sonic the Hedgehog'}), false);
});

function fixture(t, reducedMotion = () => false) {
  t.mock.timers.enable({apis: ['setInterval']});
  const animations = [];
  function node(className = '') {
    return {
      className, children: [], style: {}, attributes: {},
      setAttribute(key, value) { this.attributes[key] = value; },
      getAttribute(key) { return this.attributes[key]; },
      appendChild(child) { this.children.push(child); },
      cloneNode() {
        const copy = node(this.className);
        copy.children = this.children.map(child => child.cloneNode(true));
        copy.attributes = {...this.attributes};
        return copy;
      },
      get classList() { return {add: name => { this.className += ' ' + name; }}; },
      querySelector(sel) { return this.children.find(child => child.className.split(' ').includes(sel.slice(1))); },
      querySelectorAll(sel) { return this.children.filter(child => child.className === sel); },
      animate(frames, timing) {
        const deferred = Promise.withResolvers();
        const clip = {element: this, frames, timing, finished: deferred.promise,
          finish: deferred.resolve, cancel() { this.cancelled = true; deferred.reject(new Error('cancelled')); }};
        // Ring spins have no finished handler in production.
        clip.finished.catch(() => {});
        animations.push(clip);
        return clip;
      },
    };
  }

  const brand = node('bn-brand'), base = node('bn-brand__layer'), mark = node('bn-brand__mark');
  brand.offsetWidth = 114;
  for (let x = 0; x < 7; x++) {
    const rect = node('rect');
    rect.attributes = {x: 16 + x * 13, y: 35, width: 8, height: 34};
    mark.appendChild(rect);
  }
  base.appendChild(mark);
  brand.appendChild(base);
  const originalDocument = globalThis.document;
  globalThis.document = {createElement: () => node()};
  t.after(() => { globalThis.document = originalDocument; });
  const mode = createSonicMode(brand, {reducedMotion});
  t.after(() => mode.destroy());
  const blue = brand.querySelector('.bn-brand__layer--blue');
  const streak = brand.querySelector('.bn-streak');
  const clips = ms => animations.filter(a => a.timing.duration === ms);
  const finish = async ms => {
    clips(ms).filter(a => !a.cancelled).forEach(a => a.finish());
    await new Promise(resolve => setImmediate(resolve));
  };
  return {mode, brand, base, blue, streak, clips, finish};
}

const {dashMs, spinMs, spinEveryMs, fadeMs} = SONIC_TIMING;

test('Sonic mode builds one hidden copy and one streak, then spins at entry and every ten seconds', async t => {
  const {mode, brand, base, blue, streak, clips, finish} = fixture(t);
  assert.deepEqual(brand.children, [base, blue, streak]);
  assert.equal(blue.attributes['aria-hidden'], 'true');
  assert.equal(streak.attributes['aria-hidden'], 'true');
  assert.match(streak.innerHTML, /bn-streak__sheen/);
  mode.set(true);
  assert.equal(clips(dashMs).length, 3);
  assert.equal(clips(dashMs)[0].element, streak);
  await finish(dashMs);
  assert.equal(mode.state, 'on');
  assert.equal(blue.style.opacity, '1');
  assert.equal(base.style.opacity, '0');
  assert.equal(clips(spinMs).length, 7);
  assert.equal(clips(spinMs)[0].frames.length, 49);
  mode.set(true);
  assert.equal(clips(dashMs).length, 3, 'another Sonic song stays blue');
  t.mock.timers.tick(spinEveryMs - 1);
  assert.equal(clips(spinMs).length, 7);
  t.mock.timers.tick(1);
  assert.equal(clips(spinMs).length, 14);
  mode.set(false);
  assert.match(clips(dashMs)[3].frames[0].transform, /scaleX\(-1\)/);
  t.mock.timers.tick(spinEveryMs);
  assert.equal(clips(spinMs).length, 14, 'exit stops scheduling spins');
  await finish(dashMs);
  assert.equal(mode.state, 'off');
  assert.equal(base.style.opacity, '1');
});

test('the ball only spins while the streak is crossing', async t => {
  const {mode, streak, finish} = fixture(t);
  assert.notEqual(streak.attributes['data-flying'], '1');
  mode.set(true);
  assert.equal(streak.attributes['data-flying'], '1');
  await finish(dashMs);
  assert.equal(streak.attributes['data-flying'], '0');
  const css = readFileSync(new URL('../../ui/styles/sonic-mode.css', import.meta.url), 'utf8');
  assert.deepEqual(css.match(/^.*animation: bn-spin.*$/gm).map(line => line.split(' {')[0]), ['.bn-streak[data-flying="1"] .bn-streak__sheen']);
});

test('rapid playback updates finish the current dash and take the latest target', async t => {
  const {mode, clips, finish} = fixture(t);
  mode.set(true);
  mode.set(false);
  mode.set(true);
  await finish(dashMs);
  assert.equal(mode.state, 'on');
  assert.equal(clips(dashMs).length, 3);
  mode.set(false);
  mode.set(true);
  assert.equal(clips(dashMs).length, 6);
  await finish(dashMs);
  assert.equal(mode.state, 'off');
  assert.equal(clips(dashMs).length, 9, 're-entry waited for the exit');
  await finish(dashMs);
  assert.equal(mode.state, 'on');
});

test('reduced motion uses 200ms fades on playback and pause, including later spin ticks', async t => {
  const {mode, clips, finish} = fixture(t, () => true);
  mode.set(true);
  assert.equal(clips(fadeMs).length, 2);
  await finish(fadeMs);
  t.mock.timers.tick(spinEveryMs);
  mode.set(false);
  await finish(fadeMs);
  assert.equal(mode.state, 'off');
  assert.equal(clips(fadeMs).length, 4);
  assert.equal(clips(dashMs).length, 0);
  assert.equal(clips(spinMs).length, 0);
});

test('destroy cancels a pending dash', async t => {
  const {mode, clips, finish} = fixture(t);
  mode.set(true);
  mode.destroy();
  assert.ok(clips(dashMs).every(a => a.cancelled));
  await finish(dashMs);
  assert.equal(mode.state, 'off');
});

test('destroy clears the spin timer after entering Sonic mode', async t => {
  const {mode, clips, finish} = fixture(t);
  mode.set(true);
  await finish(dashMs);
  mode.destroy();
  t.mock.timers.tick(spinEveryMs);
  assert.equal(clips(spinMs).length, 7);
});
