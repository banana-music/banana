// The panel's moving lyrics: how a line is split, when it ends, and that the frame loop runs only while something moves.
// Every line here is made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();
const node = () => {
  const classes = new Set(), attributes = {};
  return {
    children: [], style: {}, offsetTop: 0, offsetHeight: 44, textContent: '',
    classList: { add: c => classes.add(c), contains: c => classes.has(c), toggle: (c, on) => on ? classes.add(c) : classes.delete(c) },
    attributes,
    setAttribute: (k, v) => { attributes[k] = v; }, removeAttribute: k => { delete attributes[k]; },
    appendChild(child) { this.children.push(child); return child; }
  };
};
document.createElement = node;
document.createTextNode = text => ({ text });
let pending = [];
globalThis.requestAnimationFrame = f => pending.push(f);
globalThis.cancelAnimationFrame = () => { pending = []; };

const { createPanelMotion, splitLine, isGap, lineEnd, LAST_LINE_MS } = await import('../../ui/js/player/lyricsPanel.js');
const { S } = await import('../../ui/js/state.js');

test('a line splits into words of whole characters, and joined scripts stay whole', () => {
  const made = splitLine('Cafe\u0301 👩‍🚀 boat');
  assert.deepEqual(made.parts.map(p => p.space ?? p.letters.map(l => l.ch).join('|')), ['C|a|f|e\u0301', ' ', '👩‍🚀', ' ', 'b|o|a|t']);
  assert.equal(made.count, 11);
  assert.equal(splitLine('قارب من ورق'), null);
  assert.equal(splitLine('שלום'), null);
  assert.equal(splitLine('नाव'), null);
});

test('empty lines and note signs are instrumental gaps', () => {
  for (const text of ['', '  ', '♪', '♪ ♫', '…', '...']) assert.ok(isGap(text), text);
  assert.equal(isGap('Oh...'), false);
});

test('a line ends at the next later start, the last one at the song end with a cap', () => {
  const lines = [{ atMs: 1000 }, { atMs: 1000 }, { atMs: 4000 }];
  assert.equal(lineEnd(lines, 0, 60000), 4000);
  assert.equal(lineEnd(lines, 2, 60000), 4000 + LAST_LINE_MS);
  assert.equal(lineEnd(lines, 2, 6000), 6000);
  assert.equal(lineEnd(lines, 2, 0), 4000 + LAST_LINE_MS);
});

test('only the sung line is split, and the frame loop runs only while it moves', () => {
  const lines = [{ atMs: 0, text: 'Paper boats' }, { atMs: 4000, text: '' }, { atMs: 8000, text: 'on a tin roof' }];
  const rows = lines.map(node);
  let shown = true;
  const motion = createPanelMotion({ element: () => ({ scrollTop: 0, clientHeight: 500 }), visible: () => shown });
  Object.assign(S, { playing: true, posMs: 1000, at: performance.now() });
  motion.prepare(rows, lines);
  motion.change(0, 0, false, null);
  const words = rows[0].children[0].children.filter(c => c.children);
  assert.deepEqual(words.map(w => w.children.map(l => l.textContent).join('')), ['Paper', 'boats']);
  assert.equal(rows[0].attributes['aria-label'], 'Paper boats');
  assert.match(words[0].children[0].style.backgroundImage, /var\(--lyr-sung\).*var\(--lyr-unsung\)/);
  assert.equal(rows[2].children[0].textContent, 'on a tin roof');
  assert.equal(rows[1].children[0].children.length, 3, 'a gap is three dots');
  assert.equal(rows[0].style.transform, 'scale(1.1)');
  assert.equal(rows[2].style.translate, '0 8px');
  assert.ok(motion.running);

  S.playing = false; motion.update();
  assert.equal(motion.running, false, 'paused');
  S.playing = true; shown = false; motion.update();
  assert.equal(motion.running, false, 'not on screen');
  shown = true; motion.update();
  assert.ok(motion.running);
  env.classes.add('reduce-motion'); motion.update();
  assert.equal(motion.running, false, 'reduced motion');
  motion.change(0, 0, false, null);
  const still = rows[0].children[0].children.filter(c => c.children).flatMap(w => w.children);
  assert.ok(still.every(l => l.style.backgroundImage === 'linear-gradient(var(--lyr-sung), var(--lyr-sung))' && l.style.transform === 'none'), 'the whole line is bright at once');
  env.classes.delete('reduce-motion');
  S.posMs = 9000; motion.change(2, 2, false, null);
  assert.equal(rows[0].children[0].textContent, 'Paper boats', 'a sung line is plain text again');
  assert.equal(rows[0].attributes['aria-label'], undefined);
  S.posMs = 8000 + LAST_LINE_MS; motion.update();
  assert.equal(motion.running, false, 'past the end of the last line');
  motion.stop();
});

test('a sung line scrolled out of view is not redrawn', () => {
  let seen;
  globalThis.IntersectionObserver = class { constructor(f) { seen = f; } observe() {} unobserve() {} disconnect() {} };
  const rows = [node()];
  const motion = createPanelMotion({ element: () => ({ scrollTop: 0, clientHeight: 500 }), visible: () => true });
  Object.assign(S, { playing: true, posMs: 1000, at: performance.now() });
  motion.prepare(rows, [{ atMs: 0, text: 'Paper boats' }]);
  motion.change(0, 0, false, null);
  seen([{ target: rows[0], isIntersecting: false }]);
  assert.equal(motion.running, false);
  seen([{ target: rows[0], isIntersecting: true }]);
  assert.ok(motion.running);
  motion.stop();
  delete globalThis.IntersectionObserver;
});

test('an emoji keeps its own colours', () => {
  const rows = [node()];
  const motion = createPanelMotion({ element: () => ({ scrollTop: 0, clientHeight: 500 }), visible: () => false });
  motion.prepare(rows, [{ atMs: 0, text: 'go \u{1F680}' }]);
  motion.change(0, 0, false, null);
  const letters = rows[0].children[0].children.filter(c => c.children).flatMap(w => w.children);
  assert.deepEqual(letters.map(l => l.className), ['lyr-l', 'lyr-l', 'lyr-l lyr-emoji']);
});
