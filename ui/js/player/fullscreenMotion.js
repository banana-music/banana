import {move, moves, rest} from '../beat.js';
import {send} from '../host.js';
import {artPath} from '../logic/clean.js';
import {parseColor} from '../logic/color.js';
import {motionReduced, whenMotionChanges} from '../motion.js';
import {S} from '../state.js';
import {artBroken, coverSvg, songCover} from '../ui/art.js';
import {refitBlend, useBackdrop} from './crossfadeBlend.js';

/* ---------- Full screen: drift and pulse (design handoff "Drift and pulse", 21 December) ----------
   Behind the player, three blurred copies of the cover drift (CSS, transform only). They are drawn from a 96 px copy of the
   cover, so the blur never works on the full picture. The copies breathe (brightness 1 to 1.06) and the cover glows in its most
   saturated colour.
   A local song moves them by how loud it is: the host's `audioLevels`, smoothed so the breath takes about two seconds to rise or
   fall, and five frequency bands for the wave mark, which never moves faster than the board's bars. Apple Music and SoundCloud
   play in their own players, whose sound Banana does not hear: those keep the board's steady 4.8 s breath and timed bars (CSS).
   The host sends the levels only while the view is open (`watchLevels`). Nothing changes on a beat. Reduced motion stops all of it: no frame runs, and the CSS animations are off.
   Run by the browser, the timed part would be shown anew in every frame of the screen, up to 180 a second, and three blurs as
   large as the window with each of them. So the page holds those animations and moves them on itself, with everything else that
   moves (beat.js). In one turn the fastest corner of a copy moves by a tenth of its blur. */

export const COPY_PX = 96;
export const BREATH_MAX = 1.06;
export const WAVE_MIN = 0.45, WAVE_MAX = 0.9;
/* The fastest of the board's bars goes from 0.45 to 0.9 in 760 ms. A bar driven by the song moves no faster. */
export const WAVE_PER_MS = (WAVE_MAX - WAVE_MIN) / 760;
/* The breath takes at least two seconds to go all the way up or down. */
export const BREATH_PER_MS = 1 / 2000;
const BREATH_EASE_MS = 650, BAR_EASE_MS = 160;
/* The glow before the cover has been read: the accent. */
export const DEFAULT_GLOW = [255, 210, 63];

const clamp01 = v => Math.min(1, Math.max(0, v));
const toward = (from, to, ease, most) => { const step = (to - from) * ease; return from + Math.max(-most, Math.min(most, step)); };

/* How far the breath goes for a loudness level (0 = 60 dB below full scale, 255 = full scale): quiet passages rest, the loudest
   parts of a mastered song reach the top. */
export const breathTarget = rms => clamp01((rms - 150) / 80);
export function stepBreath(b, target, dtMs) {
 const dt = Math.max(0, Math.min(250, dtMs));
 return clamp01(toward(b, clamp01(target), 1 - Math.exp(-dt / BREATH_EASE_MS), dt * BREATH_PER_MS));
}
export const brightnessOf = b => Math.min(BREATH_MAX, 1 + (BREATH_MAX - 1) * clamp01(b));

/* Each band against its own recent peak, so a quiet treble still moves its bar: the peak falls back slowly (about 10 dB in
   5 s) and the bar spans the 50 steps (about 12 dB) under it. */
export function bandTargets(bands, peaks, dtMs) {
 return bands.map((level, k) => {
  peaks[k] = Math.max(level, (peaks[k] || 0) - Math.max(0, dtMs) * 0.008);
  return WAVE_MIN + (WAVE_MAX - WAVE_MIN) * clamp01((level - (peaks[k] - 50)) / 50);
 });
}
export function stepBar(v, target, dtMs) {
 const dt = Math.max(0, Math.min(250, dtMs));
 return Math.min(WAVE_MAX, Math.max(WAVE_MIN, toward(v, target, 1 - Math.exp(-dt / BAR_EASE_MS), dt * WAVE_PER_MS)));
}

/* The cover's most saturated colour, from RGBA pixels: colours are grouped (3 bits a channel), groups under 1% of the picture
   and near-black ones are skipped, and the most saturated group's average wins. Null for a grey picture. */
export function mostSaturated(data) {
 const groups = new Map(); let n = 0;
 for (let i = 0; i + 3 < data.length; i += 4) {
  if (data[i + 3] < 128) continue;
  n++;
  const r = data[i], g = data[i + 1], b = data[i + 2];
  if (Math.max(r, g, b) < 64) continue;
  const key = (r >> 5) << 6 | (g >> 5) << 3 | b >> 5;
  const e = groups.get(key) || {r: 0, g: 0, b: 0, n: 0};
  e.r += r; e.g += g; e.b += b; e.n++;
  groups.set(key, e);
 }
 let best = null, most = 0.25;
 for (const e of groups.values()) {
  if (e.n < n * 0.01) continue;
  const c = [e.r / e.n, e.g / e.n, e.b / e.n], mx = Math.max(...c), sat = (mx - Math.min(...c)) / mx;
  if (sat > most) { most = sat; best = c.map(Math.round); }
 }
 return best;
}
/* A drawn placeholder cover has no picture: its most saturated colour slot glows. */
export function paletteGlow(cover) {
 const colours = (Array.isArray(cover) ? cover.slice(1) : []).map(c => typeof c === 'string' ? parseColor(c) : null).filter(Boolean);
 const sat = c => { const mx = Math.max(...c); return mx ? (mx - Math.min(...c)) / mx : 0; };
 const best = colours.sort((a, b) => sat(b) - sat(a))[0];
 return best && sat(best) > 0.25 ? best : null;
}

/* ---------- What the host says ---------- */
let levels = null, heard = false;
const byte = v => Number.isInteger(v) && v >= 0 && v <= 255;
export function cleanLevels(p) {
 if (!p || typeof p !== 'object' || Array.isArray(p) || !byte(p.rms) || !Array.isArray(p.bands) || p.bands.length !== 5 || !p.bands.every(byte)) return null;
 return {rms: p.rms, bands: p.bands.slice()};
}
/* `audioLevels`: the levels of the local song playing now, or null. A host that sends them at all is one whose local songs
   drive the motion. */
export function onAudioLevels(p) {
 levels = cleanLevels(p);
 if (levels) heard = true;
 wake();
}
/* A local song (not Apple Music, SoundCloud or another service) on a host that measures what it plays. */
export const liveSong = s => !!s && heard && !s.apple && !s.sc && !s.service;
export const motionState = () => ({levels, heard, running: moves(tick), breath: M.breath, bars: M.bars.slice()});

/* ---------- The open view ---------- */
const M = {root: null, live: false, breath: 0, bars: [WAVE_MIN, WAVE_MIN, WAVE_MIN, WAVE_MIN, WAVE_MIN], peaks: [], at: 0, written: {}, cover: undefined, painted: undefined};
const TURN_MS = 40;
/* The animations of nowplaying-views.css that the page moves on, and those of the Christmas theme's snow (christmas.css). */
const TIMED = /^(fs(Drift[123]|Breathe|Glow|Bar)|xmas-fall-\d+)$/;

export function backgroundHtml() {
 const copy = k => '<div class="fs-copy c' + k + '"></div>';
 return '<div class="fs-bg" aria-hidden="true"><div class="fs-breath">' + copy(1) + copy(2) + copy(3) + '</div></div>';
}
export const WAVE_HTML = '<span class="fs-wave" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></span>';

/* The host sends the levels only while the view is open and the window can be seen. Opening starts from rest; closing, or the
   window going out of sight (minimized), stops them. What was heard before is dropped, so it never drives what follows. */
let watching = false;
function watch(on) { if (on === watching) return; watching = on; send('watchLevels', {on}); }
const pageHidden = () => typeof document !== 'undefined' && document.hidden === true;
export function startMotion(root) {
 useBackdrop(backdrop);
 M.root = root; M.cover = M.painted = undefined; M.written = {}; M.live = false;
 M.breath = 0; M.bars = M.bars.map(() => WAVE_MIN); M.peaks = [];
 levels = null;
 watch(!pageHidden());
 wake();
}
export function stopMotion() {
 halt();
 M.root = null; M.cover = M.painted = undefined; M.live = false;
 levels = null;
 watch(false);
}
/* The window went out of sight or came back. Back in sight, the breath goes on from where it stood, toward the new levels. */
export function onPageVisibility(hidden) {
 if (!M.root) return;
 if (hidden) {
  halt(); levels = null;
  watch(false);
 } else {
  watch(true);
  wake();
 }
}
if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') document.addEventListener('visibilitychange', () => onPageVisibility(pageHidden()));

/* Called with every redraw of the open view: the copies and glow follow the cover, the classes follow the song and the player. */
export function syncMotion(s) {
 const r = M.root; if (!r) return;
 const src = s ? songCover(s.id) : null, art = src ? artPath(src.art) : undefined;
 const coverKey = art && !artBroken(art) ? art : JSON.stringify(src ? src.cover : null);
 if (M.cover !== coverKey) { M.cover = coverKey; paintCopies(r, src, art && !artBroken(art) ? art : null, coverKey); }
 else if (M.painted === coverKey) for (const c of copiesOf(r)) for (const held of c.querySelectorAll ? c.querySelectorAll(':scope > .fs-held') : []) held.remove();
 const live = liveSong(s);
 if (M.live && !live) {
  // Back to the board's timing: what the song drove is let go, and the timed animations take over from rest.
  M.written = {}; M.breath = 0; M.bars = M.bars.map(() => WAVE_MIN);
  if (r.style && r.style.removeProperty) r.style.removeProperty('--fs-b');
  for (const el of typeof r.querySelectorAll === 'function' ? r.querySelectorAll('.fs-wave i') : []) if (el.style) el.style.transform = '';
 }
 M.live = live;
 const playing = !!(S.playing || S.playPending);
 if (r.classList) { r.classList.toggle('fs-live', M.live); r.classList.toggle('fs-paused', !playing); }
 wake();
}

function setGlow(r, rgb) { if (r.style) r.style.setProperty('--fs-glow', (rgb || DEFAULT_GLOW).join(' ')); }
const copiesOf = r => typeof r.querySelectorAll === 'function' ? [...r.querySelectorAll('.fs-copy')] : [];
/* What a crossfade needs to fade the old picture over the new one (crossfadeBlend.js): the drifting copies, the box of the glow
   with its colour, and which cover they are for. Null while the view is closed. */
function backdrop() {
 const r = M.root;
 return r ? {cover: M.cover, copies: copiesOf(r), art: r.querySelector('.fs-art'), glow: r.style.getPropertyValue('--fs-glow')} : null;
}
/* A new picture goes under the old one that is still fading, and replaces everything else. */
function fillCopy(c, html) {
 const fading = c.children ? [...c.children].filter(x => x.classList.contains('song-ghost')) : [];
 c.innerHTML = html;
 if (fading.length) c.append(...fading);
}
let drawn = 0;
function paintCopies(r, src, art, key) {
 const copies = copiesOf(r);
 if (!art) {
  // A drawn cover is a small vector: each copy draws it, and its brightest slot glows.
  // Its own name for the gradient, so the old picture on top keeps its colours.
  for (const c of copies) fillCopy(c, coverSvg(src && src.cover, {stretch: true, uid: 'fs' + ++drawn}));
  setGlow(r, paletteGlow(src && src.cover));
  M.painted = key; refitBlend();
  return;
 }
 setGlow(r, null);
 if (typeof Image !== 'function') return;
 const img = new Image();
 img.decoding = 'async';
 img.onload = () => {
  if (M.root !== r || M.cover !== key) return;
  let data = null;
  copies.forEach((c, k) => {
   fillCopy(c, '<canvas width="' + COPY_PX + '" height="' + COPY_PX + '"></canvas>');
   const cv = c.querySelector('canvas'), g = cv && cv.getContext ? cv.getContext('2d', {willReadFrequently: k === 0}) : null;
   if (!g) return;
   g.drawImage(img, 0, 0, COPY_PX, COPY_PX);
   if (k === 0) { try { data = g.getImageData(0, 0, COPY_PX, COPY_PX).data; } catch { data = null; } }
  });
  setGlow(r, data ? mostSaturated(data) : null);
  M.painted = key; refitBlend();
 };
 // A picture that is gone: the drawn cover, as in front.
 img.onerror = () => { if (M.root === r && M.cover === key) paintCopies(r, src, null, key); };
 img.src = art;
}

/* Turns come while the view is open and motion is allowed. */
function wake() {
 if (moves(tick) || !M.root || pageHidden() || motionReduced()) return;
 M.at = performance.now();
 move(tick);
}
const halt = () => rest(tick);
whenMotionChanges(() => { if (motionReduced()) halt(); else wake(); });
/* The timed animations, by as much as has passed. One that has just begun is taken over from the browser here. All of them are
   read before the first is moved, or the browser would work out the whole view's styles once for each. */
function moveOn(r, dt) {
 const timed = (typeof r.getAnimations === 'function' ? r.getAnimations({subtree: true}) : []).filter(a => TIMED.test(a.animationName));
 const turns = timed.map(a => [a, a.playState === 'running', a.currentTime]);
 for (const [a, runs, at] of turns) { if (runs) a.pause(); a.currentTime = at + dt; }
}
function write(name, value, apply) { if (Math.abs((M.written[name] ?? -1) - value) < 0.002) return; M.written[name] = value; apply(value); }
function tick(now) {
 const r = M.root;
 if (!r || motionReduced()) return 0;
 const dt = now - M.at; M.at = now;
 moveOn(r, dt);
 if (M.live) follow(r, dt);
 return TURN_MS;
}
/* What a local song moves: the breath, the glow and the wave mark. */
function follow(r, dt) {
 const playing = !!(S.playing || S.playPending) && !!levels;
 M.breath = stepBreath(M.breath, playing ? breathTarget(levels.rms) : 0, dt);
 const targets = playing ? bandTargets(levels.bands, M.peaks, dt) : M.bars.map(() => WAVE_MIN);
 M.bars = M.bars.map((v, k) => stepBar(v, targets[k], dt));
 write('b', M.breath, v => r.style && r.style.setProperty('--fs-b', v.toFixed(3)));
 const bars = typeof r.querySelectorAll === 'function' ? r.querySelectorAll('.fs-wave i') : [];
 M.bars.forEach((v, k) => write('w' + k, v, x => { const el = bars[k]; if (el && el.style) el.style.transform = 'scaleY(' + x.toFixed(3) + ')'; }));
}
