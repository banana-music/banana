// Lines whose words have times: the design's motion stays as it is and only its progress follows the words, in the panel and in
// full screen. Lines without them move as before. Every line here is made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

installEnv();
const { cleanWords, letterMoves, sungShare, wordClock, wordLayer, wordProgress, LAST_WORD_MS, LINE_WORDS } = await import('../../ui/js/logic/lyricWords.js');
const { LYRICS_MOTION: M, letterFrames } = await import('../../ui/js/player/lyricsMotion.js');
const { FSL, fslLayers } = await import('../../ui/js/logic/fullscreenLyricsMotion.js');
const { focusLines } = await import('../../ui/js/logic/fullscreenLyricsLines.js');
await import('../../ui/js/host.js');
const { cleanLyrics } = await import('../../ui/js/player/lyrics.js');
const { createPanelMotion } = await import('../../ui/js/player/lyricsPanel.js');
const { S } = await import('../../ui/js/state.js');
const letters = text => [...text];

/* "Paper" is quick, "boats" is held for two seconds, then a pause, then "go". */
const TEXT = 'Paper boats go';
const WORDS = [{ from: 0, atMs: 1000 }, { from: 6, atMs: 1300, endMs: 3300 }, { from: 12, atMs: 4300, endMs: 4500 }];
const clock = wordClock(WORDS, letters(TEXT), TEXT, 8000);
const near = (a, b, why) => assert.ok(Math.abs(a - b) < 1e-9, `${why || ''} ${a} ${b}`);

test('the design\'s panel motion is its own file', () => {
  assert.equal(createHash('sha256').update(readFileSync(new URL('../../ui/js/player/lyricsMotion.js', import.meta.url), 'utf8').replaceAll('\r\n', '\n')).digest('hex'), '71e9a3e34d70508c711c2e94f811ef5fae6999726fa83dc79042f8e5fc3a92df');
});

test('a held word goes slowly, a pause holds and a quick word runs', () => {
  const at = ms => sungShare(clock, ms) * TEXT.length;
  near(at(0), 0);
  near(at(1000), 0, 'the first word starts');
  near(at(1150), 3, 'half of the quick word');
  near(at(1300), 6, 'the held word starts');
  near(at(2300), 9, 'half of the held word');
  near(at(3300), 12);
  near(at(3800), 12, 'the pause');
  near(at(4400), 13);
  near(at(4500), 14);
  near(at(99999), 14);
  let before = 0;
  for (let ms = 0; ms < 9000; ms += 7) { const now = at(ms); assert.ok(now >= before); before = now; }
});

test('the fill and the wave stand at the letter being sung, and the wave leaves once', () => {
  for (const ms of [1000, 1150, 2300, 3800, 4400]) {
    const { fill, p } = wordProgress(clock, ms), sung = sungShare(clock, ms);
    near(fill / M.fillEnd, sung); near(p / M.waveEnd, sung);
  }
  assert.ok(wordProgress(clock, 4499).p < M.waveEnd);
  assert.ok(wordProgress(clock, 4700).p < 1);
  assert.deepEqual(wordProgress(clock, 7999), { fill: 1, p: 1 }, 'then it holds still');
});

test('a last word without an end fills at once, inside its line', () => {
  const open = wordClock([{ from: 0, atMs: 1000 }], ['g', 'o'], 'go', 9000);
  assert.equal(open.knots.at(-1)[0], 1000 + LAST_WORD_MS);
  assert.equal(wordClock([{ from: 0, atMs: 1000 }], ['g', 'o'], 'go', 1100).knots.at(-1)[0], 1100);
  assert.equal(wordClock([{ from: 0, atMs: 1000 }], ['g', 'o'], 'go', 900).knots.at(-1)[0], 1000);
});

test('emoji, accents, words in one piece and words that share a time', () => {
  const text = '\u{1F469}\u200D\u{1F680} e\u0301 yo', units = ['\u{1F469}\u200D\u{1F680}', ' ', 'e\u0301', ' ', 'y', 'o'];
  const c = wordClock([{ from: 0, atMs: 0 }, { from: 6, atMs: 100 }, { from: 9, atMs: 100 }], units, text, 5000);
  near(sungShare(c, 99.999999999) * 6, 2, 'the emoji and its space');
  near(sungShare(c, 100) * 6, 4, 'the second of two words at one time');
  const arabic = 'قلبي يغني', whole = wordClock([{ from: 0, atMs: 0 }, { from: 5, atMs: 1000, endMs: 2000 }], ['قلبي', ' ', 'يغني'], arabic, 5000);
  near(sungShare(whole, 1500) * 3, 2.5);
  // Two parts of one piece: it fills in two steps.
  const parts = wordClock([{ from: 0, atMs: 0 }, { from: 2, atMs: 1000, endMs: 1500 }], ['قلبي'], 'قلبي', 5000);
  near(sungShare(parts, 1000), .5);
  assert.equal(wordClock(WORDS, letters('Paper boat go'), TEXT, 8000), null, 'the pieces are of another text');
});

test('only well formed word times are kept, and a bad one costs the line its words and nothing else', () => {
  assert.deepEqual(cleanWords(WORDS, TEXT), WORDS);
  for (const bad of [null, [], 'x', [{ from: 0 }], [{ from: -1, atMs: 1 }], [{ from: .5, atMs: 1 }], [{ from: 99, atMs: 1 }], [{ from: 0, atMs: NaN }], [{ from: 0, atMs: 5, endMs: 4 }], [{ from: 0, atMs: 5, endMs: null }],
    [{ from: 0, atMs: 5 }, { from: 6, atMs: 4 }], [{ from: 6, atMs: 5 }, { from: 0, atMs: 6 }], Array(LINE_WORDS + 1).fill({ from: 0, atMs: 1 })]) {
    assert.equal(cleanWords(bad, TEXT), null, JSON.stringify(bad)?.slice(0, 60));
    assert.deepEqual(cleanLyrics({ synced: [{ atMs: 1, text: TEXT, words: bad }] }).synced, [{ atMs: 1, text: TEXT }]);
  }
  assert.deepEqual(cleanLyrics({ synced: [{ atMs: 1000, text: TEXT, words: WORDS }] }).synced[0].words, WORDS);
});

test('the panel\'s plain numbers are the design\'s motion, letter by letter', () => {
  const number = /-?[\d.]+(?=%)/g;
  for (const count of [1, 9, 40]) for (const lineIndex of [0, 2, 7]) for (let p = 0; p <= 1; p += .04) for (const fill of [p, Math.min(1, p + .13)]) {
    const t = 3 + p * 5, what = [count, lineIndex, p, fill].join(' '), frame = { p, t, lineIndex, state: 'active' };
    const wave = letterFrames('x'.repeat(count), frame), fills = letterFrames('x'.repeat(count), { ...frame, p: fill });
    letterMoves(count, frame, fill).forEach((m, k) => {
      assert.ok(Math.abs(m.ty - wave[k].ty) < 1e-9, 'lift ' + what);
      const [sung, unsung] = fills[k].background.match(number).map(Number);
      assert.ok(Math.abs(m.edge - unsung) <= .5 && Math.abs(m.edge - 60 - sung) <= .5, 'fill ' + what);
      assert.equal(m.crest ? `drop-shadow(0 0 ${(3 + 6 * m.crest).toFixed(1)}px rgba(245,241,230,${(.5 * m.crest).toFixed(2)}))` : 'none', wave[k].filter, 'glow ' + what);
    });
  }
});

/* ---------- The panel ---------- */
const node = () => {
  const classes = new Set(), attributes = {};
  return { children: [], style: {}, offsetTop: 0, offsetHeight: 44, textContent: '', attributes,
    classList: { add: c => classes.add(c), contains: c => classes.has(c), toggle: (c, on) => on ? classes.add(c) : classes.delete(c) },
    setAttribute: (k, v) => { attributes[k] = v; }, removeAttribute: k => { delete attributes[k]; }, appendChild(c) { this.children.push(c); return c; }, remove() {},
    offsetWidth: 200, getBoundingClientRect: () => ({ left: 0, top: 0, width: 200, height: 26 }), getContext() { return this.pen || (this.pen = pen()); } };
};
/* A canvas pen that remembers how many fully bright columns it copied. */
const pen = () => {
  const g = { bright: 0, clearRect() { this.bright = 0; }, drawImage(...a) { if (this.globalAlpha === 1) this.bright += a[7]; }, measureText: () => ({ fontBoundingBoxAscent: 20, fontBoundingBoxDescent: 6 }) };
  for (const name of ['setTransform', 'fillText', 'fillRect', 'save', 'restore', 'beginPath', 'rect', 'clip']) g[name] = () => {};
  return g;
};
globalThis.getComputedStyle = () => ({ fontWeight: '700', fontSize: '20px', fontFamily: 'x', color: '#fff' });
document.createElement = node;
document.createTextNode = text => ({ text });
globalThis.requestAnimationFrame = () => 1;
globalThis.cancelAnimationFrame = () => {};

test('in the panel each line follows its own words, a line without them keeps its steady pace, and a seek or pause needs nothing more', () => {
  const lines = [{ atMs: 1000, text: TEXT, words: WORDS }, { atMs: 1000, text: 'Papierboote' }, { atMs: 8000, text: 'Tin roof' }];
  const rows = lines.map(node), motion = createPanelMotion({ element: () => ({ scrollTop: 0, clientHeight: 500 }), visible: () => true });
  const to = ms => { Object.assign(S, { playing: false, posMs: ms, at: performance.now() }); motion.update(); };
  const bright = row => rows[row].children[0].children.find(c => c.className === 'lyr-canvas').pen.bright;
  motion.prepare(rows, lines);
  to(3800); motion.change(0, 1, false, null);
  const held = bright(0), steady = bright(1);
  to(4200);
  assert.ok(held > 0);
  assert.equal(bright(0), held, 'the pause holds the fill');
  assert.ok(bright(1) > steady, 'the line without word times goes on');
  to(1000);
  assert.equal(bright(0), 0, 'a seek back');
  S.playing = true; S.posMs = 6000; S.at = performance.now(); motion.update();
  assert.ok(motion.running, 'the slower of the two lines keeps the loop going');
  motion.change(2, 2, false, null);
  motion.stop(); S.playing = false;
});

test('a line that ended runs no loop until the next one', () => {
  const rows = [node(), node()], motion = createPanelMotion({ element: () => ({ scrollTop: 0, clientHeight: 500 }), visible: () => true });
  motion.prepare(rows, [{ atMs: 1000, text: TEXT, words: WORDS }, { atMs: 60000, text: 'Tin roof' }]);
  Object.assign(S, { playing: true, posMs: 4000, at: performance.now() });
  motion.change(0, 0, false, null);
  assert.ok(motion.running);
  Object.assign(S, { posMs: 7000, at: performance.now() }); motion.update();
  assert.equal(motion.running, false);
  motion.stop(); S.playing = false;
});

/* ---------- Full screen ---------- */
const same = (a, b, why) => {
  assert.equal(a.letters.length, b.letters.length);
  const numbers = s => [...s.matchAll(/-?\d+(\.\d+)?/g)].map(m => +m[0]);
  a.letters.forEach((f, j) => {
    const g = b.letters[j];
    for (const key of ['ty', 'opacity', 'scale']) assert.ok(Math.abs(f[key] - g[key]) < 1e-5, `${why} ${key} ${j}: ${f[key]} ${g[key]}`);
    for (const key of ['filter', 'background']) { const x = numbers(f[key]), y = numbers(g[key]); assert.equal(x.length, y.length, `${why} ${key} ${j}: ${f[key]} | ${g[key]}`); x.forEach((v, n) => assert.ok(Math.abs(v - y[n]) <= 1.01, `${why} ${key} ${j}`)); }
  });
};

test('a line of full screen comes, sways and goes exactly as the design has it', () => {
  // Words timed so that the wave has the design's own steady pace: then the whole layer must be the design's.
  const text = 'Tin drums in the rain', make = words => focusLines([{ atMs: 0, text: 'First' }, { atMs: 4000, text, words }, { atMs: 9000, text: 'Next' }], 20000);
  const steady = make(), timed = make([{ from: 0, atMs: 4000, endMs: 4000 + 5000 * FSL.waveEnd }]);
  assert.ok(timed[1].clock && !steady[1].clock);
  let seen = 0;
  for (const still of [false, true]) for (const [on, off] of [[-5, null], [5, null], [-5, 6.4]]) for (let s = 3.5; s < 9.6; s += .05) {
    const a = fslLayers(steady, s, on, off, still), b = fslLayers(timed, s, on, off, still).map(l => wordLayer(timed, l, s, on, off, still));
    assert.deepEqual(b.map(l => [l.index, l.kind, l.leaving]), a.map(l => [l.index, l.kind, l.leaving]));
    a.forEach((layer, n) => {
      if (layer.index !== 1) { assert.deepEqual(b[n], layer, 'other lines are left alone'); return; }
      seen++;
      // The design's fill lags its wave, so only what moves is compared.
      same({ letters: b[n].letters.map((f, j) => ({ ...f, background: layer.letters[j].background })) }, layer, `s ${s.toFixed(2)}`);
    });
  }
  assert.ok(seen > 300);
});

test('in full screen the fill follows the words, also with reduced motion, and holds in a pause', () => {
  const lines = focusLines([{ atMs: 1000, text: TEXT, words: WORDS }, { atMs: 8000, text: 'Next' }], 20000);
  const fill = (s, still) => wordLayer(lines, fslLayers(lines, s, -5, null, still)[0], s, -5, null, still).letters.map(f => f.background);
  for (const still of [false, true]) {
    assert.deepEqual(fill(3.4, still), fill(4.2, still), 'the pause');
    assert.notDeepEqual(fill(4.2, still), fill(4.45, still));
    assert.match(fill(2.3, still)[8], /#F5F1E6 40%/, 'the third letter of the held word has just been sung');
    assert.match(fill(2.3, still)[9], /#F5F1E6 -60%/, 'and the fourth has not');
  }
});
