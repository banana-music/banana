// The panel's moving lyrics: how a line is split, when it ends, and that the frame loop runs only while something moves.
// Every line here is made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';
import { installScreen } from './screen.mjs';

const env = installEnv();
const node = () => {
  const classes = new Set(), attributes = {};
  return {
    children: [], style: {}, offsetTop: 0, offsetHeight: 44, textContent: '',
    classList: { add: c => classes.add(c), contains: c => classes.has(c), toggle: (c, on) => on ? classes.add(c) : classes.delete(c) },
    attributes,
    setAttribute: (k, v) => { attributes[k] = v; }, removeAttribute: k => { delete attributes[k]; },
    appendChild(child) { this.children.push(child); return child; }, remove() { this.removed = true; },
    offsetWidth: 200, getBoundingClientRect: () => ({ left: 0, top: 0, width: 200, height: 26 }),
    getContext() { return this.pen || (this.pen = pen()); }
  };
};
/* A canvas pen that remembers what it copied, and how strong. Every pen notes how far its clips reach. */
let clips = [];
const pen = () => {
  const g = { drawn: [], cleared: 0, clearRect() { this.cleared++; this.drawn = []; }, drawImage(...a) { this.drawn.push({ from: a[0], y: a[6], alpha: this.globalAlpha }); }, measureText: () => ({ fontBoundingBoxAscent: 20, fontBoundingBoxDescent: 6 }) };
  for (const name of ['setTransform', 'fillText', 'fillRect', 'save', 'restore', 'beginPath', 'clip']) g[name] = () => {};
  g.rect = (x, y, w, h) => clips.push([x + w, y + h]);
  return g;
};
globalThis.getComputedStyle = () => ({ fontWeight: '700', fontSize: '20px', fontFamily: 'x', color: '#fff' });
const canvasOf = row => row.children[0].children.find(c => c.className === 'lyr-canvas' && !c.removed);
document.createElement = node;
document.createTextNode = text => ({ text });
let pending = [];
globalThis.requestAnimationFrame = f => pending.push(f);
globalThis.cancelAnimationFrame = () => { pending = []; };

const { createPanelMotion, splitLine, isGap, lineEnd, LAST_LINE_MS } = await import('../../ui/js/player/lyricsPanel.js');
const { createLetters } = await import('../../ui/js/player/lyricsLetters.js');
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
  const words = rows[0].children[0].children.filter(c => c.className === 'lyr-word');
  assert.deepEqual(words.map(w => w.children.map(l => l.textContent).join('')), ['Paper', 'boats']);
  assert.equal(rows[0].attributes['aria-label'], 'Paper boats');
  const drawn = canvasOf(rows[0]).pen.drawn;
  assert.equal(new Set(drawn.map(d => d.from)).size, 2, 'the letters and their glow come from two sheets');
  assert.ok(drawn.some(d => d.alpha === 1) && drawn.some(d => d.alpha === .58), 'some letters are sung, some are not');
  assert.ok(words[0].children.every(l => !Object.keys(l.style).length), 'the letters in the page are left alone');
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
  assert.equal(rows[0].children[0].textContent, 'Paper boats', 'the whole line is plain text, bright at once');
  assert.equal(rows[0].children[0].style.transform, 'none');
  env.classes.delete('reduce-motion');
  motion.update();
  assert.ok(canvasOf(rows[0]), 'and moves again when animations are back');
  S.posMs = 9000; motion.change(2, 2, false, null);
  assert.equal(rows[0].children[0].textContent, 'Paper boats', 'a sung line is plain text again');
  assert.equal(rows[0].attributes['aria-label'], undefined);
  S.posMs = 8000 + LAST_LINE_MS; motion.update();
  assert.equal(motion.running, false, 'past the end of the last line');
  motion.stop();
});

test('the letters get a turn for every step of the wave: 60 a second for a quick line, 30 for a slow one', () => {
  const screen = installScreen();
  try {
    const turns = (text, ms, words, hz = 180) => {
      const rows = [node(), node()];
      const motion = createPanelMotion({ element: () => ({ scrollTop: 0, clientHeight: 500 }), visible: () => true });
      // Long enough for the beat to find out the screen's pace anew.
      screen.run(6000, hz);
      Object.assign(S, { playing: true, posMs: 0, at: performance.now() });
      motion.prepare(rows, [{ atMs: 0, text, words }, { atMs: ms, text: 'boats' }]);
      motion.change(0, 0, false, null);
      // A line that is kept whole has no letters to draw: its turns are the frames it asks for.
      const canvas = canvasOf(rows[0]), drawn = () => canvas ? canvas.pen.cleared : screen.turns;
      screen.run(ms / 4, hz);
      const from = drawn();
      screen.run(ms / 2, hz);
      motion.stop();
      assert.equal(screen.waiting, 0);
      return (drawn() - from) / ms * 2000;
    };
    const near = (is, what) => assert.ok(Math.abs(is - what) <= 4, is + ' turns a second, not ' + what);
    near(turns('paper boats go down the river tonight', 1600), 60);
    // Every third frame there, not every second one.
    near(turns('paper boats go down the river tonight', 1600, undefined, 144), 48);
    near(turns('paper boats go down the river', 3000), 45);
    near(turns('oh paper', 6000), 30);
    // A held word is as slow as a slow line.
    near(turns('paper boats', 4000, [{ from: 0, atMs: 0, endMs: 100 }, { from: 6, atMs: 3800, endMs: 4000 }]), 30);
    // A line that is kept whole has a sharp edge going over it.
    near(turns('قوارب من ورق', 6000), 60);
  } finally { screen.remove(); }
});

test('a full sheet of glows starts again before a glow would reach over its edge', () => {
  const letters = Array.from({ length: 40 }, (_, i) => Object.assign(node(), { textContent: String.fromCodePoint(0x4e00 + i) }));
  clips = [];
  assert.ok(createLetters(node(), node(), letters, () => false, true));
  assert.ok(clips.length > 40 * 6, 'more glows than one sheet holds');
  assert.deepEqual(clips.filter(([right, bottom]) => right > 1024 || bottom > 1024), []);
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
  const letters = rows[0].children[0].children.filter(c => c.className === 'lyr-word').flatMap(w => w.children);
  assert.deepEqual(letters.map(l => l.className), ['lyr-l', 'lyr-l', 'lyr-l lyr-emoji']);
});

test('slides run without the page, and a change during a slide goes on from where the line is', () => {
  const lines = [0, 400, 800, 1200].map(atMs => ({ atMs, text: 'boats' }));
  const el = { scrollTop: 0, clientHeight: 500 }, slides = [];
  const rows = lines.map((_, k) => ({ ...node(), offsetTop: 100 + k * 44, animate(frames, options) { slides.push({ k, frames, options }); return { cancel() {} }; } }));
  const real = performance.now; let now = real.call(performance);
  performance.now = () => now;
  Object.assign(S, { playing: true, posMs: 0, at: now });
  const motion = createPanelMotion({ element: () => el, visible: () => true });
  try {
    motion.prepare(rows, lines);
    motion.change(0, 0, false, null);
    assert.equal(slides.length, 0, 'nothing slides into place');
    motion.change(1, 1, true, () => { el.scrollTop = 44; });
    const first = slides.filter(s => s.k === 2)[0];
    assert.deepEqual(first.frames, [{ translate: '0 52px' }, { translate: '0 8px' }]);
    assert.equal(first.options.delay, 70);
    assert.ok(slides.every(s => !s.options.composite), 'an animation that adds up would need the page on every frame');
    slides.length = 0; now += 400;
    motion.change(2, 2, true, () => { el.scrollTop = 88; });
    const y = f => parseFloat(f.translate.split(' ')[1]), frames = slides.filter(s => s.k === 3)[0].frames;
    assert.ok(y(frames[0]) > 52 && y(frames[0]) < 96, 'the rest of the first slide is still in it');
    assert.equal(y(frames.at(-1)), 8);
    assert.ok(frames.every((f, i) => !i || y(f) <= y(frames[i - 1])), 'it never turns back');
    slides.length = 0; now += 5000;
    motion.change(0, 0, true, () => { el.scrollTop = 0; });
    assert.ok(slides.length && slides.every(s => s.options.delay === 0), 'lines that move down go together');
  } finally { performance.now = real; motion.stop(); }
});

test('only the lines whose blur changes get it from the frame loop, and it ends on the design’s value', () => {
  const lines = [0, 4000, 8000].map(atMs => ({ atMs, text: 'boats' })), rows = lines.map(node), blur = k => rows[k].children[0].style.filter ?? 'none';
  const real = performance.now; let now = real.call(performance) + 1e6;
  performance.now = () => now;
  Object.assign(S, { playing: false, posMs: 4000, at: now });
  const motion = createPanelMotion({ element: () => ({ scrollTop: 0, clientHeight: 500 }), visible: () => true });
  const frame = () => { const f = pending.shift(); if (f) f(now); };
  try {
    motion.prepare(rows, lines);
    motion.change(0, 0, false, null);
    assert.deepEqual([blur(0), blur(1), blur(2)], ['none', 'blur(0.40px)', 'blur(0.40px)']);
    pending = [];
    motion.change(1, 1, true, null);
    assert.ok(motion.running, 'also while the song is paused');
    now += 350; frame();
    assert.ok(parseFloat(blur(0).slice(5)) > 1 && parseFloat(blur(0).slice(5)) < 2);
    motion.stop(); motion.update();
    now += 400; frame();
    assert.deepEqual([blur(0), blur(1), blur(2)], ['blur(2.00px)', 'none', 'blur(0.40px)']);
    assert.equal(motion.running, false);
  } finally { performance.now = real; motion.stop(); }
});
