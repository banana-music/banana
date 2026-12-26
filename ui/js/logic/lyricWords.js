import {LYRICS_MOTION, smoothstep} from '../player/lyricsMotion.js';
import {FSL, fslLayers} from './fullscreenLyricsMotion.js';

/* ---------- Lines whose words have times ----------
   A line without them fills at a steady pace. With them the design's own motion runs on, only its progress comes from the words:
   a held word fills slowly, a pause holds and a quick part runs. A word has a time only when the lyrics give one.
   The design lets the wave run ahead of the fill, which suits a steady pace. Here both stand at the letter being sung, so the
   motion is asked twice: once for the fill and once for everything that moves. */

/* The last word's end is sometimes missing. It then fills this fast, because nothing says that it is held. */
export const LAST_WORD_MS = 250;
/* After the last word the wave rolls off the line at the pace the line was sung, and never quicker than this. */
const ROLL_MS = 300;
export const LINE_WORDS = 200;

/* The words of a line as the page can use them, or null: {from, atMs, endMs?} in order, `from` a place in the text. */
export function cleanWords(words, text) {
 if (!Array.isArray(words) || !words.length || words.length > LINE_WORDS) return null;
 let from = 0, at = 0;
 const out = [];
 for (const w of words) {
  if (!w || !Number.isInteger(w.from) || w.from < from || w.from >= text.length || !Number.isFinite(w.atMs) || w.atMs < at) return null;
  if (w.endMs !== undefined && !(Number.isFinite(w.endMs) && w.endMs >= w.atMs)) return null;
  from = w.from; at = w.atMs;
  out.push(w.endMs === undefined ? {from, atMs: at} : {from, atMs: at, endMs: w.endMs});
 }
 return out;
}

/* When each piece of a line is sung. `units` are the pieces the motion counts, spaces included, and `endMs` is the line's end.
   `knots` are [time, pieces sung by then]. Null when the pieces are not the text the places were counted in. */
export function wordClock(words, units, text, endMs) {
 if (!words || units.join('') !== text) return null;
 const starts = [];
 let length = 0;
 for (const unit of units) { starts.push(length); length += unit.length; }
 const place = from => {
  let k = starts.length - 1;
  while (k > 0 && starts[k] > from) k--;
  return k + (from - starts[k]) / units[k].length;
 };
 const knots = [];
 words.forEach((w, k) => {
  const next = words[k + 1];
  const end = next ? Math.min(w.endMs ?? next.atMs, next.atMs) : w.endMs ?? Math.max(w.atMs, Math.min(w.atMs + LAST_WORD_MS, endMs));
  knots.push([w.atMs, k ? place(w.from) : 0], [end, next ? place(next.from) : units.length]);
 });
 return {knots, count: units.length};
}

/* The share of the line that has been sung at `ms`. */
export function sungShare({knots, count}, ms) {
 let k = knots.length - 1;
 while (k >= 0 && knots[k][0] > ms) k--;
 if (k < 0) return 0;
 if (k === knots.length - 1) return 1;
 const [at, from] = knots[k], [end, to] = knots[k + 1];
 return (from + (to - from) * (ms - at) / (end - at)) / count;
}

/* The two values of the motion's `p` at `ms`: for the fill, and for the wave and the swell. Both reach 1 once the wave has
   left, and from then on the line holds still. */
export function wordProgress(clock, ms, {fillEnd, waveEnd} = LYRICS_MOTION) {
 const {knots} = clock, end = knots[knots.length - 1][0], share = sungShare(clock, ms);
 if (ms < end) return {fill: share * fillEnd, p: share * waveEnd};
 const roll = Math.max(ROLL_MS, (end - knots[0][0]) * (1 - waveEnd) / waveEnd), past = Math.min(1, (ms - end) / roll);
 return {fill: fillEnd + (1 - fillEnd) * past, p: waveEnd + (1 - waveEnd) * past};
}

/* The design's motion of a line's letters as plain numbers: how far each is lifted (`ty`, px), how far the fill has come across
   it (`edge`, percent of its width, where the soft edge ends) and how strongly it glows (`crest`). The same math as letterFrames
   in lyricsMotion.js, which writes it out as CSS for every letter; a canvas would have to read that back 60 times a second.
   `fill` is the fill's own progress where the words have times. */
export function letterMoves(count, {p, t, lineIndex}, fill = p) {
 const M = LYRICS_MOTION, swell = M.swellPx * smoothstep(p / M.swellEase) * (1 - smoothstep((p - (1 - M.swellEase)) / M.swellEase));
 const sung = Math.min(1, fill / M.fillEnd) * count, wave = p / M.waveEnd * count, amp = 1 - smoothstep((wave - count) / M.waveFadeLetters);
 return Array.from({length: count}, (_, j) => {
  const crest = amp * Math.exp(-(((j + .5 - wave) / M.crestWidth) ** 2));
  return {
   ty: swell * Math.sin(2 * Math.PI * (t / M.swellPeriod) - j * M.swellLetterPhase - lineIndex * M.swellLinePhase) - M.restLift * smoothstep((wave - j) / M.restRamp) - M.crestLift * crest,
   edge: Math.max(-M.fillSoft, Math.min(100 + M.fillSoft, (sung - j) * 100)),
   crest: crest > .05 ? crest : 0
  };
 });
}

/* The same for a line of full screen. Its motion works out the progress from the line's start and end, which also time how the
   line comes and goes. So the line is asked for alone, with a start and an end that give the progress of its words, and is told
   when to come and go. Being alone it counts as the first line, whose swell is moved to where this line's is. */
const LONG_S = 1e7;
export function wordLayer(lines, layer, s, on, off, still) {
 const line = lines[layer.index], clock = layer.kind === 'text' && s >= line.start ? line.clock : null;
 if (!clock) return layer;
 const M = FSL, k = layer.index, shift = k * M.swellLinePhase * M.swellPeriod / (2 * Math.PI);
 const change = i => i <= 0 ? lines[0].start : i >= lines.length ? Infinity : lines[i].start - Math.min(M.lead, M.leadMaxShare * (lines[i - 1].end - lines[i - 1].start));
 const enter = Math.max(change(k) + M.inDelay, on + M.modeInDelay), exit = Math.min(change(k + 1), off ?? Infinity);
 const at = p => {
  const start = s - shift - Math.max(p, 1e-6) * LONG_S;
  return fslLayers([{text: line.text, start, end: start + LONG_S}], s - shift, enter - shift - M.modeInDelay, exit - shift, still)[0];
 };
 const {fill, p} = wordProgress(clock, s * 1000, M), moves = at(p), fills = at(fill);
 if (!moves || !fills) return layer;
 return {...layer, letters: moves.letters.map((f, j) => ({...f, background: fills.letters[j].background}))};
}
