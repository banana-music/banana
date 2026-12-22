import {wordClock} from './lyricWords.js';

/* ---------- Synced lyrics as the lines full screen shows one at a time ----------
   Turns the app's lines ({atMs, text}) into what fullscreenLyricsMotion.js reads ({text, start, end} in seconds). The motion
   splits a line with [...text], so `text` here is an array: one entry per piece that moves on its own. That is a letter as a
   reader sees it (an emoji or an accented letter stays in one piece), or a whole word in a script whose letters join. */

/* The last line has no next one: it lasts until the song ends, and no longer than this. */
export const LAST_LINE_MS = 8000;
/* A song that starts singing later than this opens with the dots of an instrumental gap. */
export const INTRO_MS = 3000;
/* A line longer than this moves word by word, so it never becomes hundreds of layers. */
export const LETTERS_MAX = 160;

export const isGap = text => /^[\s♪♫♬…·•.]*$/u.test(text);

/* Scripts whose letters join, reorder or hang from one stroke: a word of theirs falls apart when it is split. */
const JOINED = /[\p{Script=Arabic}\p{Script=Syriac}\p{Script=Thaana}\p{Script=Nko}\p{Script=Adlam}\p{Script=Mongolian}\p{Script=Devanagari}\p{Script=Bengali}\p{Script=Gurmukhi}\p{Script=Gujarati}\p{Script=Oriya}\p{Script=Tamil}\p{Script=Telugu}\p{Script=Kannada}\p{Script=Malayalam}\p{Script=Sinhala}\p{Script=Khmer}\p{Script=Myanmar}]/u;
/* Hebrew letters do not join, but split into boxes they would lose their right-to-left order. */
const RTL_CHAR = '[\\p{Script=Arabic}\\p{Script=Hebrew}\\p{Script=Syriac}\\p{Script=Thaana}\\p{Script=Nko}\\p{Script=Adlam}]';
const RTL = new RegExp(RTL_CHAR, 'u'), RTL_FIRST = new RegExp('^[^\\p{L}]*' + RTL_CHAR, 'u');
/* Written without spaces: such a line may wrap between its words, which only a dictionary knows. */
const UNSPACED = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}\p{Script=Myanmar}]/u;
const OPENING = /^[\p{Ps}\p{Pi}]+$/u;
/* A colour emoji filled like a letter would turn into a flat shape. */
const EMOJI = /\p{Emoji_Presentation}|\p{Regional_Indicator}|\uFE0F/u;
/* Accents and the marks of other scripts can reach over the line box, which would cut them off. */
const TALL = /[^ -~]/;

const segmenter = granularity => typeof Intl !== 'undefined' && Intl.Segmenter ? new Intl.Segmenter(undefined, {granularity}) : null;
const letters = segmenter('grapheme'), words = segmenter('word');
const lettersOf = text => letters ? [...letters.segment(text)].map(s => s.segment) : [...text];

/* The pieces of a word between which a line may wrap. Punctuation stays with the word before it, an opening bracket with the
   word after it. */
function wrapPieces(word) {
 if (!words || !UNSPACED.test(word)) return [word];
 const out = [];
 let opening = '';
 for (const {segment, isWordLike} of words.segment(word)) {
  if (OPENING.test(segment)) opening += segment;
  else if (!isWordLike && out.length && !opening) out[out.length - 1] += segment;
  else { out.push(opening + segment); opening = ''; }
 }
 if (opening) out.push(opening);
 return out;
}

/* A line's words and the pieces in them. `units` is every piece in singing order, spaces included, as the motion counts them;
   `words` says how to draw them: {units: [{ch, i, emoji, tall}], rtl, spaced}, `spaced` when a space comes before the word. */
export function splitLine(raw) {
 const text = raw.trim().replace(/\s+/gu, ' ');
 const units = [], out = [], whole = text.length > LETTERS_MAX;
 text.split(' ').forEach((token, n) => {
  if (n) units.push(' ');
  wrapPieces(token).forEach((piece, k) => {
   const rtl = RTL.test(piece), kept = whole || rtl || JOINED.test(piece);
   const word = {rtl, spaced: n > 0 && k === 0, units: []};
   for (const ch of kept ? [piece] : lettersOf(piece)) { word.units.push({ch, i: units.length, emoji: EMOJI.test(ch), tall: TALL.test(ch)}); units.push(ch); }
   out.push(word);
  });
 });
 return {text, units, words: out, rtl: RTL_FIRST.test(text)};
}

/* One entry per line that gets the screen for itself. Lines that share a time (a line and its translation) show the first of
   them, and gaps in a row are one gap. */
export function focusLines(synced, durationMs) {
 const kept = [];
 for (const {atMs, text, words} of synced) {
  const last = kept[kept.length - 1], gap = isGap(text);
  if (last && last.gap && last.atMs === atMs && !gap) kept.pop();
  else if (last && (last.atMs === atMs || last.gap && gap)) continue;
  kept.push({atMs, raw: text, gap, words});
 }
 if (kept.length && kept[0].atMs > 0) {
  if (kept[0].gap) kept[0].atMs = 0;
  else if (kept[0].atMs >= INTRO_MS) kept.unshift({atMs: 0, raw: '', gap: true});
 }
 return kept.map((line, k) => {
  const next = kept[k + 1], cap = line.atMs + LAST_LINE_MS;
  // The dots after the last words count down to the end of the song.
  const end = next ? next.atMs : durationMs > line.atMs ? (line.gap ? durationMs : Math.min(durationMs, cap)) : cap;
  let split = null, clock;
  return {
   start: line.atMs / 1000, end: end / 1000,
   get split() { return split || (split = splitLine(line.raw)); },
   get text() { return line.gap ? '' : this.split.units; },
   /* When its pieces are sung, where the words have times. */
   get clock() { return clock === undefined ? clock = line.words && !line.gap ? wordClock(line.words, this.split.units, line.raw, end) : null : clock; }
  };
 });
}
