import {motionReduced, whenMotionReduced} from '../motion.js';
import {wordClock, wordFrames, wordProgress} from '../logic/lyricWords.js';
import {bezier} from '../shellResize.js';
import {S, curSong} from '../state.js';
import {themeKey} from '../themes.js';
import {createLetters} from './lyricsLetters.js';
import {LYRICS_MOTION as M, dotFrames, lineStyle} from './lyricsMotion.js';
import {lyricsTime} from './lyricsOffset.js';

/* ---------- How synced lyrics move in the Now playing panel ----------
   The numbers and the math are lyricsMotion.js. The lines stay where layout puts them inside the view's own scroll box, so
   the wheel, the keys and a click work on real positions: at a line change the view scrolls at once and every line is
   animated from where it was. Only the line being sung is split into letters and only it is redrawn each frame, on a canvas
   (lyricsLetters.js).
   What a line change costs depends on who does the work. The slides, scales and fades are the browser's own animations, which
   it runs without the page. A blur it can run only with the page's help, on every frame of a fast screen, so the two lines
   whose blur changes get theirs here, with the letters. Every other blur sits on the text inside the moving line, where the
   browser draws it once. */

/* The current line's top, as a share of the lyrics area's height (190px on the 572px board). */
export const FOCUS = 190 / 572;
/* The last line has no next one: it lasts until the song ends, and no longer than this. */
export const LAST_LINE_MS = 8000;
/* The letters are redrawn at most about 60 times a second, the design's rate: a faster screen would pay for it in CPU alone.
   The lines' slides are the browser's own and run at the screen's rate. */
const FRAME_MS = 1000 / 60 - 2;
const slideEase = bezier(M.lineEase.match(/[\d.]+/g).map(Number)), fadeEase = bezier([.25, .1, .25, 1]);

export const isGap = text => /^[\s♪♫♬…·•.]*$/u.test(text);

/* Scripts whose letters join or reorder, and right-to-left ones: split into boxes they would fall apart. */
const WHOLE = /[\p{Script=Arabic}\p{Script=Hebrew}\p{Script=Syriac}\p{Script=Thaana}\p{Script=Nko}\p{Script=Adlam}\p{Script=Mongolian}\p{Script=Devanagari}\p{Script=Bengali}\p{Script=Gurmukhi}\p{Script=Gujarati}\p{Script=Oriya}\p{Script=Tamil}\p{Script=Telugu}\p{Script=Kannada}\p{Script=Malayalam}\p{Script=Sinhala}\p{Script=Khmer}\p{Script=Myanmar}]/u;
const RTL = /^[^\p{L}]*[\p{Script=Arabic}\p{Script=Hebrew}\p{Script=Syriac}\p{Script=Thaana}\p{Script=Nko}\p{Script=Adlam}]/u;
/* A colour emoji clipped to a gradient would turn into a flat shape, so it keeps its own colours and only moves. */
const EMOJI = /\p{Emoji_Presentation}|\p{Regional_Indicator}|\uFE0F/u;
const segmenter = typeof Intl !== 'undefined' && Intl.Segmenter ? new Intl.Segmenter() : null;

/* A line as words of what a reader sees as single characters, with the spaces between them; null for a line kept whole.
   `count` is every character, spaces included, as the wave counts them. */
const charsOf = text => segmenter ? [...segmenter.segment(text)].map(s => s.segment) : [...text];
export function splitLine(text) {
 if (WHOLE.test(text)) return null;
 const chars = charsOf(text);
 const parts = [];
 let word = null;
 chars.forEach((ch, i) => {
  if (/^\s+$/.test(ch)) { parts.push({space: ch}); word = null; return; }
  if (!word) { word = {letters: []}; parts.push(word); }
  word.letters.push({ch, i});
 });
 return {count: chars.length, parts};
}

/* When the line at `i` stops being sung: the next later start, or the song's end. */
export function lineEnd(lines, i, durationMs) {
 const start = lines[i].atMs;
 for (let k = i + 1; k < lines.length; k++) if (lines[k].atMs > start) return lines[k].atMs;
 const cap = start + LAST_LINE_MS;
 return durationMs > start ? Math.min(durationMs, cap) : cap;
}

const light = () => !!document.documentElement.classList.contains('light');

const span = (className, text) => {
 const s = document.createElement('span');
 s.className = className;
 if (text !== undefined) s.textContent = text;
 return s;
};
/* A lift in tenths of a pixel: finer steps cannot be seen and would rewrite every letter on every frame. */
const px = y => (Math.round(y * 10) / 10).toFixed(1);
/* Writes a style only when it changed, so a letter that holds still is not repainted. */
const set = (el, name, value) => {
 const seen = el.lyrSeen || (el.lyrSeen = {});
 if (seen[name] !== value) { seen[name] = value; el.style[name] = value; }
};

export function createPanelMotion({element, visible}) {
 /* One entry per line button: its text wrapper, its letters while it is sung, its dots. */
 let rows = [], lines = [], first = -1, last = -1, request = 0, wait = 0, placed = false, painted = 0, beat = 0, skipped = 0;

 /* A sung line scrolled out of view is left as it is, and drawn again when it comes back. */
 const away = new Set();
 let watcher = null;
 function watch() {
  if (watcher) watcher.disconnect();
  away.clear();
  watcher = typeof IntersectionObserver === 'function' ? new IntersectionObserver(entries => {
   for (const e of entries) if (e.isIntersecting) away.delete(e.target); else away.add(e.target);
   if (first >= 0) { if (!motionReduced()) draw(); run(); }
  }, {root: element()}) : null;
 }
 /* A sung line that wraps anew is drawn anew. The browser tells: to ask it on every frame has it work out the page's styles. */
 const sizes = typeof ResizeObserver === 'function' ? new ResizeObserver(entries => {
  let changed = false;
  for (const {target, contentRect: {width, height}} of entries) {
   const row = rows.find(r => r.box === target), size = width + ' ' + height;
   if (!row || !row.letters) continue;
   if (row.size ? row.size !== size : !row.art) { row.look = ''; changed = true; }
   row.size = size;
  }
  if (changed && !motionReduced()) draw();
 }) : null;
 const unseen = () => { for (let k = first; k >= 0 && k <= last; k++) if (!away.has(rows[k].node)) return false; return true; };

 function prepare(nodes, synced) {
  stop();
  if (sizes) sizes.disconnect();
  lines = synced; first = last = -1; placed = false;
  rows = [...nodes].map((node, k) => {
   const {text, words} = synced[k], row = {node, text, words, clock: null, end: -1, gap: isGap(text), space: 0, box: null, letters: null, art: null, look: '', size: '', dots: null, blur: 0, fade: null, moves: []};
   node.textContent = '';
   if (row.gap) {
    node.classList.add('lyr-gap');
    node.setAttribute('aria-label', 'Instrumental break');
    row.box = span('lyr-dots');
    row.box.setAttribute('aria-hidden', 'true');
    row.dots = [0, 1, 2].map(() => row.box.appendChild(span('lyr-dot')));
   } else row.box = span('lyr-text', text);
   node.appendChild(row.box);
   return row;
  });
  watch();
 }

 function split(row) {
  const parts = splitLine(row.text);
  row.node.setAttribute('aria-label', row.text);
  row.box.textContent = '';
  if (!parts) {
   const whole = span('lyr-whole', row.text);
   whole.setAttribute('dir', 'auto');
   whole.setAttribute('aria-hidden', 'true');
   row.box.appendChild(whole);
   row.letters = [whole]; row.count = 0; row.rtl = RTL.test(row.text);
   return;
  }
  row.letters = []; row.count = parts.count;
  for (const part of parts.parts) {
   if (part.space !== undefined) { row.box.appendChild(document.createTextNode(part.space)); continue; }
   const word = row.box.appendChild(span('lyr-word'));
   word.setAttribute('aria-hidden', 'true');
   for (const {ch, i} of part.letters) row.letters[i] = word.appendChild(span(EMOJI.test(ch) ? 'lyr-l lyr-emoji' : 'lyr-l', ch));
  }
 }

 function join(row) {
  if (!row.letters) return;
  row.letters = row.art = null; row.look = row.size = '';
  if (sizes) sizes.unobserve(row.box);
  row.node.removeAttribute('aria-label');
  row.box.textContent = row.text;
 }

 /* One line at progress `p`. `t` is the song's own clock, so a pause holds the swell too. `fill` is how far the letters are
    bright, where the words' own times say so. */
 function paint(row, k, state, p, t, still, fill = p) {
  // Reduced motion shows the current line finished: nothing fills across it.
  const frame = {p: still && state === 'active' ? 1 : p, t, lineIndex: k, state};
  if (row.gap) {
   dotFrames(frame).forEach((f, i) => {
    const dot = row.dots[i];
    set(dot, 'opacity', String(f.opacity));
    set(dot, 'transform', still ? 'none' : `translate3d(0, ${px(f.ty)}px, 0) scale(${f.scale.toFixed(3)})`);
   });
   return;
  }
  // With reduced motion the current line is plain text, bright as a whole from the moment it is current.
  if (still) return;
  if (!row.letters) split(row);
  if (!row.count) {
   const at = Math.min(1, fill / M.fillEnd) * 100, to = row.rtl ? 270 : 90;
   const whole = row.letters[0];
   set(whole, 'backgroundImage', `linear-gradient(${to}deg, var(--lyr-sung) ${at.toFixed(1)}%, var(--lyr-unsung) ${at.toFixed(1)}%)`);
   // The dots' first swell is the line's own.
   set(row.box, 'transform', `translate3d(0, ${px(dotFrames(frame)[0].ty)}px, 0)`);
   return;
  }
  // The letters are drawn again for another theme, screen or wrapping. The glow is cream light on a dark panel; on the light
  // theme it would only smudge.
  const flat = light(), look = flat + ' ' + globalThis.devicePixelRatio + themeKey();
  if (row.look !== look) {
   if (row.art) row.art.remove();
   row.look = look;
   row.art = createLetters(row.node, row.box, row.letters, ch => EMOJI.test(ch), !flat);
   row.box.classList.toggle('lyr-drawn', !!row.art);
   if (sizes) sizes.observe(row.box);
  }
  if (row.art) row.art.draw(wordFrames(row.count, frame, fill), !flat);
 }

 /* How far each line being sung is: at a steady pace from its start to its end, or as its words are sung. `p` is the line that
    has the furthest to go. */
 function progress() {
  if (first < 0) return {p: 0, t: 0, sung: []};
  const ms = lyricsTime(), start = lines[first].atMs, end = lineEnd(lines, last, (curSong() || {}).durationMs);
  const p = Math.max(0, Math.min(1, (ms - start) / (end - start || 1)));
  const sung = rows.slice(first, last + 1).map(row => {
   if (!row.words) return {p};
   if (row.end !== end) { row.end = end; row.clock = wordClock(row.words, charsOf(row.text), row.text, end); }
   return row.clock ? wordProgress(row.clock, ms) : {p};
  });
  return {p: Math.min(...sung.map(s => s.p)), t: ms / 1000, sung};
 }

 function draw() {
  const {p, t, sung} = progress(), still = motionReduced();
  for (let k = first; k >= 0 && k <= last; k++) if (!away.has(rows[k].node)) paint(rows[k], k, 'active', sung[k - first].p, t, still, sung[k - first].fill);
  return p;
 }

 /* The blur of a line that has just become, or stopped being, the current one. Returns whether any is still changing. */
 function fades(now) {
  let more = false;
  for (const row of rows) {
   const f = row.fade;
   if (!f) continue;
   const x = Math.min(1, Math.max(0, now - f.at) / M.lineFadeMs);
   row.blur = f.from + (f.to - f.from) * fadeEase(x);
   if (x === 1) row.fade = null; else more = true;
   blurred(row);
  }
  return more;
 }
 const blurred = row => set(row.box, 'filter', row.blur ? `blur(${row.blur.toFixed(2)}px)` : 'none');

 const stop = () => { if (request) cancelAnimationFrame(request); clearTimeout(wait); request = wait = skipped = 0; };
 /* A frame the loop would skip still costs the page a turn, so it asks for the next one only just before that is due: right
    after the last of the screen's frames it leaves out. `beat` is the time between those, seen when two follow each other. */
  function next(now) {
  const idle = beat ? (Math.ceil(FRAME_MS / beat) - 1) * beat + 1 : FRAME_MS - 5;
  wait = setTimeout(() => { wait = 0; request = requestAnimationFrame(frame); }, Math.max(0, now + idle - performance.now()));
 }
 const moving = () => first >= 0 && S.playing && !motionReduced() && !unseen() && visible();
 function frame(now) {
  request = 0;
  if (skipped && now > skipped) beat = beat ? Math.min(beat, now - skipped) : now - skipped;
  skipped = now - painted < FRAME_MS ? now : 0;
  if (skipped) { request = requestAnimationFrame(frame); return; }
  painted = now;
  const fading = fades(performance.now());
  // Past the end of its time the line holds still.
  const singing = first >= 0 && S.playing && !motionReduced() && !unseen() && draw() < 1;
  if (fading || singing) next(now);
 }
 /* Starts or stops the frame loop to match what is on screen. Reads layout, so never call it from the loop. */
 function run() {
  if (!rows.some(row => row.fade) && (!moving() || progress().p >= 1)) { stop(); return; }
  if (!request && !wait) request = requestAnimationFrame(frame);
 }

 const blurOf = offset => parseFloat(lineStyle(offset).filter.slice(5)) || 0;
 const gapOf = k => k > last && last >= 0 || first < 0 ? M.futureExtraGap : 0;

 /* The lines from `from` to `to` are now being sung (-1 before the first). `scroll` moves the view to rest on them, or is
    null while the listener scrolls by hand. */
 function change(from, to, animate, scroll) {
  const el = element(), still = motionReduced();
  const move = animate && placed && !still;
  const tops = move ? rows.map((row, k) => topOf(row, k, el)) : null;
  // Only the lines being sung are watched: the browser checks every watched line on every frame.
  if (watcher) for (let k = first; k >= 0 && k <= last; k++) watcher.unobserve(rows[k].node);
  away.clear();
  first = from; last = to;
  if (watcher) for (let k = first; k >= 0 && k <= last; k++) watcher.observe(rows[k].node);
  rows.forEach((row, k) => {
   const offset = first < 0 ? k + 1 : k < first ? k - first : k > last ? k - last : 0;
   const look = lineStyle(offset), now = offset === 0;
   if (!now || still) join(row);
   const s = row.node.style;
   s.transition = move ? look.transition : 'none';
   set(row.node, 'transform', `scale(${look.scale})`);
   set(row.node, 'opacity', String(look.opacity));
   set(row.node, 'translate', `0 ${look.extraGapBefore}px`);
   row.node.classList.toggle('lyr-past', offset < 0);
   // A sung line stays lifted.
   set(row.box, 'transform', offset < 0 && !still ? `translateY(${-M.restLift}px)` : 'none');
   if (!now && row.gap) paint(row, k, offset < 0 ? 'past' : 'future', 0, 0, still);
  });
  // The letters are drawn before the view is measured, so none shows transparent for a frame.
  draw();
  if (scroll) scroll();
  placed = true;
  settleOn(move ? tops.map((from, k) => ({from, to: topOf(rows[k], k, el), tall: rows[k].node.offsetHeight})) : null, el.clientHeight);
  run();
 }

 const topOf = (row, k, el) => row.node.offsetTop - el.scrollTop + gapOf(k);

 /* Every line starts where it was and settles where it now is, and its blur follows. `places` has each line's top before and
    after, or is null when the lines jump. */
 function settleOn(places, height) {
  const now = performance.now();
  rows.forEach((row, k) => {
   const place = places && places[k], blur = blurOf(first < 0 || k > last ? 1 : k < first ? -1 : 0);
   // Lines that are out of sight before and after need nothing.
   const seen = !!place && Math.min(place.from, place.to) <= height && Math.max(place.from, place.to) >= -place.tall;
   if (blur !== (row.fade ? row.fade.to : row.blur)) {
    row.fade = seen ? {from: row.blur, to: blur, at: now} : null;
    if (!seen) { row.blur = blur; blurred(row); }
   }
   if (seen) slide(row, k, place.from - place.to, height, now);
  });
 }
 function slide(row, k, by, height, now) {
  // A long jump is not slid.
  if (typeof row.node.animate !== 'function' || Math.abs(by) < .5 || Math.abs(by) > height) return;
  // Lines moving down, after a seek back, go together: with a stagger each would run over the slower one under it.
  const gap = gapOf(k), delay = by < 0 ? 0 : lineStyle(Math.max(0, k - Math.max(0, last))).delayMs, end = m => m.at + m.delay + M.lineMoveMs;
  const going = row.moves.filter(m => end(m) > now);
  row.moves = [...going, {by, delay, at: now}];
  if (row.slide) row.slide.cancel();
  if (!going.length) {
   row.slide = row.node.animate([{translate: `0 ${gap + by}px`}, {translate: `0 ${gap}px`}], {duration: M.lineMoveMs, easing: M.lineEase, fill: 'backwards', delay});
   return;
  }
  // A change during a change: the slides add up, so the line never jerks. They are added here, because the browser would need
  // the page on every frame to do it.
  const duration = Math.max(...row.moves.map(end)) - now, steps = Math.ceil(duration / 16);
  const left = (m, t) => m.by * (1 - slideEase(Math.max(0, Math.min(1, (t - m.at - m.delay) / M.lineMoveMs))));
  const frames = Array.from({length: steps + 1}, (_, i) => ({translate: `0 ${(gap + row.moves.reduce((sum, m) => sum + left(m, now + duration * i / steps), 0)).toFixed(2)}px`}));
  row.slide = row.node.animate(frames, {duration, fill: 'backwards'});
 }

 /* Reduce animations came on mid-song: no movement is left running and the current line turns bright. */
 function settle() {
  stop();
  for (const row of rows) {
   const {node} = row;
   if (row.fade) { row.blur = row.fade.to; row.fade = null; blurred(row); }
   row.moves = [];
   if (node.classList.contains('is-now')) join(row);
   if (typeof node.getAnimations === 'function') for (const a of node.getAnimations()) a.cancel();
   node.style.transition = 'none';
  }
  rows.forEach((row, k) => { set(row.box, 'transform', 'none'); if (row.gap && (k < first || k > last)) paint(row, k, k < first ? 'past' : 'future', 0, 0, true); });
  draw();
 }
 whenMotionReduced(settle);

 return {
  prepare,
  change,
  /* The same line, a new position or a pause: redraw once and keep the loop in step. */
  // With reduced motion nothing changes until the line does.
  // While the loop runs it draws the next frame itself.
  update() { run(); if (first >= 0 && !request && !wait && !motionReduced()) draw(); },
  stop,
  clear() { stop(); if (sizes) sizes.disconnect(); if (watcher) watcher.disconnect(); watcher = null; away.clear(); rows = []; lines = []; first = last = -1; placed = false; },
  get running() { return !!(request || wait); }
 };
}
