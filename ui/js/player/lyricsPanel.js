import {motionReduced, whenMotionReduced} from '../motion.js';
import {wordClock, wordFrames, wordProgress} from '../logic/lyricWords.js';
import {S, curSong, position} from '../state.js';
import {LYRICS_MOTION as M, dotFrames, lineStyle} from './lyricsMotion.js';

/* ---------- How synced lyrics move in the Now playing panel ----------
   The numbers and the math are lyricsMotion.js. The lines stay where layout puts them inside the view's own scroll box, so
   the wheel, the keys and a click work on real positions: at a line change the view scrolls at once and every line is
   animated from where it was. Only the line being sung is split into letters and only it is redrawn each frame. */

/* The current line's top, as a share of the lyrics area's height (190px on the 572px board). */
export const FOCUS = 190 / 572;
/* The last line has no next one: it lasts until the song ends, and no longer than this. */
export const LAST_LINE_MS = 8000;
/* The letters are redrawn at most about 60 times a second, the design's rate: a faster screen would pay for it in CPU alone.
   The lines' slides are the browser's own and run at the screen's rate. */
const FRAME_MS = 1000 / 60 - 2;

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

/* The module draws in the board's cream. The page draws the same roles in the theme's own text colours (lyrics.css). */
const themed = background => background.replaceAll(M.unsungColor, 'var(--lyr-unsung)').replaceAll(M.sungColor, 'var(--lyr-sung)').replaceAll(M.futureColor, 'var(--lyr-future)');
/* With reduced motion the current line is bright as a whole, from the moment it is current. */
const BRIGHT = 'linear-gradient(var(--lyr-sung), var(--lyr-sung))';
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
 let rows = [], lines = [], first = -1, last = -1, request = 0, placed = false, painted = 0;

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
 const unseen = () => { for (let k = first; k >= 0 && k <= last; k++) if (!away.has(rows[k].node)) return false; return true; };

 function prepare(nodes, synced) {
  stop();
  lines = synced; first = last = -1; placed = false;
  rows = [...nodes].map((node, k) => {
   const {text, words} = synced[k], row = {node, text, words, clock: null, end: -1, gap: isGap(text), space: 0, box: null, letters: null, dots: null};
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
  if (row.gap || row.letters) return;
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
  row.letters = null;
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
  if (!row.letters) return;
  if (!row.count) {
   const at = still ? 100 : Math.min(1, fill / M.fillEnd) * 100, to = row.rtl ? 270 : 90;
   const whole = row.letters[0];
   set(whole, 'backgroundImage', `linear-gradient(${to}deg, var(--lyr-sung) ${at.toFixed(1)}%, var(--lyr-unsung) ${at.toFixed(1)}%)`);
   // The dots' first swell is the line's own.
   set(row.box, 'transform', still ? 'none' : `translate3d(0, ${px(dotFrames(frame)[0].ty)}px, 0)`);
   return;
  }
  const flat = light();
  wordFrames(row.count, frame, fill).forEach((f, i) => {
   const letter = row.letters[i];
   if (!letter) return; // A space: the page leaves it as plain text, so the line can wrap there.
   set(letter, 'backgroundImage', still ? BRIGHT : themed(f.background));
   set(letter, 'transform', still ? 'none' : `translate3d(0, ${px(f.ty)}px, 0)`);
   // The glow is cream light on a dark panel; on the light theme it would only smudge.
   set(letter, 'filter', still || flat ? 'none' : f.filter);
  });
 }

 /* How far each line being sung is: at a steady pace from its start to its end, or as its words are sung. `p` is the line that
    has the furthest to go. */
 function progress() {
  if (first < 0) return {p: 0, t: 0, sung: []};
  const ms = position(), start = lines[first].atMs, end = lineEnd(lines, last, (curSong() || {}).durationMs);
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

 const stop = () => { if (request) cancelAnimationFrame(request); request = 0; };
 const moving = () => first >= 0 && S.playing && !motionReduced() && !unseen() && visible();
 function frame(now) {
  request = 0;
  if (first < 0 || !S.playing || motionReduced() || unseen()) return;
  if (now - painted < FRAME_MS) { request = requestAnimationFrame(frame); return; }
  painted = now;
  // Past the end of its time the line holds still.
  if (draw() < 1) request = requestAnimationFrame(frame);
 }
 /* Starts or stops the frame loop to match what is on screen. Reads layout, so never call it from the loop. */
 function run() {
  if (!moving() || progress().p >= 1) { stop(); return; }
  if (!request) request = requestAnimationFrame(frame);
 }

 const gapOf = k => k > last && last >= 0 || first < 0 ? M.futureExtraGap : 0;

 /* The lines from `from` to `to` are now being sung (-1 before the first). `scroll` moves the view to rest on them, or is
    null while the listener scrolls by hand. */
 function change(from, to, animate, scroll) {
  const el = element(), still = motionReduced();
  const move = animate && placed && !still;
  const tops = move ? rows.map((row, k) => row.node.offsetTop - el.scrollTop + gapOf(k)) : null;
  // Only the lines being sung are watched: the browser checks every watched line on every frame.
  if (watcher) for (let k = first; k >= 0 && k <= last; k++) watcher.unobserve(rows[k].node);
  away.clear();
  first = from; last = to;
  if (watcher) for (let k = first; k >= 0 && k <= last; k++) watcher.observe(rows[k].node);
  rows.forEach((row, k) => {
   const offset = first < 0 ? k + 1 : k < first ? k - first : k > last ? k - last : 0;
   const look = lineStyle(offset), now = offset === 0;
   if (!now) join(row);
   if (now) split(row);
   const s = row.node.style;
   s.transition = move ? look.transition : 'none';
   set(row.node, 'transform', `scale(${look.scale})`);
   set(row.node, 'opacity', String(look.opacity));
   set(row.node, 'filter', look.filter);
   set(row.node, 'translate', `0 ${look.extraGapBefore}px`);
   row.node.classList.toggle('lyr-past', offset < 0);
   // A sung line stays lifted.
   if (!now) set(row.box, 'transform', offset < 0 && !still ? `translate3d(0, ${-M.restLift}px, 0)` : 'none');
   else if (row.count) set(row.box, 'transform', 'none');
   if (!now && row.gap) paint(row, k, offset < 0 ? 'past' : 'future', 0, 0, still);
  });
  // The letters are drawn before the view is measured, so none shows transparent for a frame.
  draw();
  if (scroll) scroll();
  placed = true;
  if (move) slide(el, tops);
  run();
 }

 /* Every line starts where it was and settles where it now is. Animations add up, so a change during a change stays smooth. */
 function slide(el, tops) {
  const height = el.clientHeight;
  rows.forEach((row, k) => {
   const node = row.node;
   if (typeof node.animate !== 'function') return;
   const top = node.offsetTop - el.scrollTop + gapOf(k), by = tops[k] - top;
   // Lines that are out of sight before and after need nothing, and a long jump is not slid.
   if (Math.abs(by) < .5 || Math.abs(by) > height || Math.min(top, tops[k]) > height || Math.max(top, tops[k]) < -node.offsetHeight) return;
   node.animate([{translate: `0 ${by}px`}, {translate: '0 0'}], {duration: M.lineMoveMs, easing: M.lineEase, composite: 'add', fill: 'backwards', delay: lineStyle(Math.max(0, k - Math.max(0, last))).delayMs});
  });
 }

 /* Reduce animations came on mid-song: no movement is left running and the current line turns bright. */
 function settle() {
  stop();
  for (const {node} of rows) {
   if (typeof node.getAnimations === 'function') for (const a of node.getAnimations()) a.cancel();
   node.style.transition = 'none';
  }
  rows.forEach((row, k) => { if (k < first || k > last) set(row.box, 'transform', 'none'); if (row.gap && (k < first || k > last)) paint(row, k, k < first ? 'past' : 'future', 0, 0, true); });
  draw();
 }
 whenMotionReduced(settle);

 return {
  prepare,
  change,
  /* The same line, a new position or a pause: redraw once and keep the loop in step. */
  // With reduced motion nothing changes until the line does.
  // While the loop runs it draws the next frame itself.
  update() { run(); if (first >= 0 && !request && !motionReduced()) draw(); },
  stop,
  clear() { stop(); if (watcher) watcher.disconnect(); watcher = null; away.clear(); rows = []; lines = []; first = last = -1; placed = false; },
  get running() { return !!request; }
 };
}
