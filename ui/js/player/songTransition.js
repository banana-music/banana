import {$} from '../ui/dom.js';
import {settleBlend} from './crossfadeBlend.js';

/* Song-change transition. Every value lives in SONG_TRANSITION, shared by the reusable
   createSongTransition({slot, cover, title, artist}) helper and the app places painted by
   onPlayerChange: player bar, Now playing panel, the big sidebar cover and, while it is open, the full-screen Now playing view. A future lyrics header can
   use createSongTransition with cover:null/slot:null and only title and artist. */

export const SONG_TRANSITION = {
 // Old cover lifts away and fades on top of the new one. translateY is a fraction of the cover's own height.
 out: {duration: 260, delay: 0, easing: 'cubic-bezier(.4, 0, 1, 1)', to: {translateY: -0.08, scale: 0.94, opacity: 0}},
 // New cover rises in from below with a soft spring and a separate opacity fade.
 coverIn: {duration: 640, delay: 60, easing: 'cubic-bezier(.34, 1.56, .64, 1)', from: {translateY: 0.14, scale: 0.88}},
 coverFade: {duration: 220, delay: 60, easing: 'ease-out'},
 // Title then artist slide up 8px and fade in.
 titleIn: {duration: 380, delay: 40, easing: 'cubic-bezier(.22, 1, .36, 1)', fromY: 8},
 artistIn: {duration: 380, delay: 90, easing: 'cubic-bezier(.22, 1, .36, 1)', fromY: 8},
 // The player bar's skip motion (play bar handoff, "skip nudge"): the cover and then the title and artist slide in from the
 // side the skip went toward (right for Next, left for Previous), 18px and opacity 0 to rest over .34s; the text follows .04s
 // later. The bar has no old-cover copy: only the new song moves. Every other place keeps the lift and rise above.
 skip: {duration: 340, textDelay: 40, easing: 'cubic-bezier(.2, .8, .2, 1)', fromX: 18}
};
export const SONG_TRANSITION_TOTAL_MS = Math.max(
 SONG_TRANSITION.out.delay + SONG_TRANSITION.out.duration,
 SONG_TRANSITION.coverIn.delay + SONG_TRANSITION.coverIn.duration,
 SONG_TRANSITION.coverFade.delay + SONG_TRANSITION.coverFade.duration,
 SONG_TRANSITION.titleIn.delay + SONG_TRANSITION.titleIn.duration,
 SONG_TRANSITION.artistIn.delay + SONG_TRANSITION.artistIn.duration,
 SONG_TRANSITION.skip.textDelay + SONG_TRANSITION.skip.duration
);

// The kit helper: an explicit boolean setting wins; otherwise fall back to the OS reduced-motion query.
// The app reads motionReduced() instead, which ORs Banana's setting with the live OS query.
export function prefersReducedMotion(appSetting) {
 if (typeof appSetting === 'boolean') return appSetting;
 return typeof window !== 'undefined' && typeof window.matchMedia === 'function'
  ? window.matchMedia('(prefers-reduced-motion: reduce)').matches : false;
}

const nowMs = () => (typeof performance !== 'undefined' && typeof performance.now === 'function' ? performance.now() : Date.now());
export const hasAnimate = el => !!(el && typeof el.animate === 'function');
export const removeNode = el => {
 if (!el) return;
 if (typeof el.remove === 'function') el.remove();
 else if (el.parentNode && typeof el.parentNode.removeChild === 'function') el.parentNode.removeChild(el);
};
const cancelAnimations = list => {
 for (const a of list || []) { try { if (a && typeof a.cancel === 'function') a.cancel(); } catch (_) { /* already gone */ } }
};
const seekAnimation = (a, elapsed) => { if (a && elapsed > 0) { try { a.currentTime = elapsed; } catch (_) { /* no timeline in a stub */ } } };
const dirOf = direction => direction === 'prev' ? -1 : 1;
const percent = value => `${Math.round(value * 10000) / 100}%`;

/* A place inside a hidden layout (Now playing with the panel off or the narrow layout, the hidden sidebar
   cover) has no on-screen old cover to freeze, and starting an animation there would leave an old-cover copy
   waiting when the place is shown again. */
function isLayoutShown(el) {
 if (!el || el.hidden === true) return false;
 if (typeof el.hasAttribute === 'function' && el.hasAttribute('hidden')) return false;
 if (typeof getComputedStyle === 'function') {
  const cs = getComputedStyle(el);
  if (cs && (cs.display === 'none' || cs.visibility === 'hidden' || cs.visibility === 'collapse')) return false;
 }
 return true;
}

/* Freezes the current on-screen state of a cover, including a half-finished animation, as a detached clone. */
export function cloneCover(cover) {
 if (!cover || !isLayoutShown(cover) || typeof cover.cloneNode !== 'function' || typeof getComputedStyle !== 'function') return null;
 const cs = getComputedStyle(cover);
 const g = cover.cloneNode(true);
 if (!g) return null;
 if (typeof g.removeAttribute === 'function') g.removeAttribute('id');
 if (typeof g.setAttribute === 'function') g.setAttribute('aria-hidden', 'true');
 if (g.classList && typeof g.classList.add === 'function') g.classList.add('song-ghost');
 if (g.style) {
  const transform = cs && cs.transform && cs.transform !== 'none' ? cs.transform : '';
  const opacity = cs && cs.opacity !== undefined && cs.opacity !== '' ? cs.opacity : '1';
  Object.assign(g.style, {position: 'absolute', margin: '0', zIndex: '2', pointerEvents: 'none', transform, opacity});
 }
 return g;
}
const cloneElement = el => el && typeof el.cloneNode === 'function' ? el.cloneNode(true) : null;

function mountGhost(slot, cover, ghost) {
 if (!slot || !cover || !ghost || !ghost.style || typeof slot.appendChild !== 'function') return false;
 let left = 0, top = 0, width = 0, height = 0;
 try {
  const sr = typeof slot.getBoundingClientRect === 'function' ? slot.getBoundingClientRect() : null;
  const cr = typeof cover.getBoundingClientRect === 'function' ? cover.getBoundingClientRect() : null;
  if (sr && cr && Number.isFinite(cr.width) && Number.isFinite(cr.height) && cr.width > 0 && cr.height > 0) {
   left = cr.left - sr.left; top = cr.top - sr.top; width = cr.width; height = cr.height;
  }
 } catch (_) { /* use fallbacks */ }
 if (!(width > 0)) width = cover.offsetWidth || slot.offsetWidth || 0;
 if (!(height > 0)) height = cover.offsetHeight || slot.offsetHeight || 0;
 Object.assign(ghost.style, {
  inset: 'auto', left: left + 'px', top: top + 'px',
  width: width ? width + 'px' : '100%', height: height ? height + 'px' : '100%'
 });
 slot.appendChild(ghost);
 return true;
}

function animateGhost(ghost, direction, elapsed = 0) {
 if (!hasAnimate(ghost)) return null;
 const S = SONG_TRANSITION, dir = dirOf(direction);
 const a = ghost.animate(
  [{}, {transform: `translateY(${percent(S.out.to.translateY * dir)}) scale(${S.out.to.scale})`, opacity: 0}],
  {duration: S.out.duration, delay: S.out.delay, easing: S.out.easing, fill: 'forwards'}
 );
 seekAnimation(a, elapsed);
 return a;
}

function animateNew({cover, title, artist}, direction, elapsed = 0, place = null) {
 const S = SONG_TRANSITION, dir = dirOf(direction), anims = [];
 const add = (el, frames, options, endMs) => {
  if (!hasAnimate(el) || elapsed >= endMs) return;
  const a = el.animate(frames, options);
  seekAnimation(a, elapsed);
  anims.push(a);
 };
 if (place === 'bar') {
  const K = S.skip, slide = [{opacity: 0, transform: `translateX(${K.fromX * dir}px)`}, {opacity: 1, transform: 'none'}];
  add(cover, slide, {duration: K.duration, delay: 0, easing: K.easing, fill: 'backwards'}, K.duration);
  for (const el of [title, artist]) add(el, slide, {duration: K.duration, delay: K.textDelay, easing: K.easing, fill: 'both'}, K.textDelay + K.duration);
  return anims;
 }
 if (cover) {
  add(cover,
   [{transform: `translateY(${percent(S.coverIn.from.translateY * dir)}) scale(${S.coverIn.from.scale})`}, {transform: 'none'}],
   {duration: S.coverIn.duration, delay: S.coverIn.delay, easing: S.coverIn.easing, fill: 'backwards'},
   S.coverIn.delay + S.coverIn.duration);
  add(cover, [{opacity: 0}, {opacity: 1}],
   {duration: S.coverFade.duration, delay: S.coverFade.delay, easing: S.coverFade.easing, fill: 'backwards'},
   S.coverFade.delay + S.coverFade.duration);
 }
 for (const [el, spec] of [[title, S.titleIn], [artist, S.artistIn]]) {
  if (!el) continue;
  add(el,
   [{opacity: 0, transform: `translateY(${spec.fromY * dir}px)`}, {opacity: 1, transform: 'none'}],
   {duration: spec.duration, delay: spec.delay, easing: spec.easing, fill: 'backwards'},
   spec.delay + spec.duration);
 }
 return anims;
}

/* Running reusable helpers settle too when reduced motion turns on mid-animation. */
const activeHelpers = new Set();
export const activeHelperCount = () => activeHelpers.size;

/* Reusable place helper from the kit. It works on persistent nodes; title and artist alone are enough
   for a lyrics-style header with no cover (pass cover:null and omit slot). */
export function createSongTransition({slot, cover, title, artist}) {
 let ghost = null, running = [], runSeq = 0;
 const cancelRunning = () => { cancelAnimations(running); running = []; };
 function snapshot() {
  if (!slot || !cover || typeof slot.appendChild !== 'function') return;
  if (!isLayoutShown(slot)) return;
  const g = cloneCover(cover);
  if (!g) return;
  if (g.style) Object.assign(g.style, {inset: '0', width: '100%', height: '100%'});
  if (ghost) removeNode(ghost);
  ghost = g;
  slot.appendChild(g);
 }
 function settle() {
  runSeq += 1;
  cancelRunning();
  if (ghost) { removeNode(ghost); ghost = null; }
  activeHelpers.delete(api);
 }
 function run({direction = 'next', reducedMotion = false} = {}) {
  runSeq += 1;
  const runId = runSeq;
  cancelRunning();
  if (reducedMotion) { if (ghost) { removeNode(ghost); ghost = null; } activeHelpers.delete(api); return; }
  const anims = [];
  if (ghost) {
   const g = ghost, a = animateGhost(g, direction, 0);
   if (a) {
    const done = () => { if (runSeq !== runId) return; removeNode(g); if (ghost === g) ghost = null; };
    if (a.finished && typeof a.finished.then === 'function') a.finished.then(done).catch(() => {});
    anims.push(a);
   } else { removeNode(g); ghost = null; }
  }
  anims.push(...animateNew({cover, title, artist}, direction, 0));
  running = anims;
  if (!anims.length) { activeHelpers.delete(api); return; }
  activeHelpers.add(api);
  // Unregister once every animation of this run has settled (finished or cancelled). An earlier run settling
  // late must not clear the helper while a newer run is still active.
  let left = anims.length;
  const finishOne = () => {
   left -= 1;
   if (left > 0 || runSeq !== runId) return;
   running = [];
   activeHelpers.delete(api);
  };
  for (const a of anims) {
   const finished = a && a.finished;
   if (finished && typeof finished.then === 'function') finished.then(finishOne, finishOne);
   else finishOne();
  }
 }
 const api = {snapshot, run, settle};
 return api;
}

/* ---------- App places ---------- */
const placeStates = new Map();
let pendingDirection = null;
const DIRECTION_WINDOW_MS = 2000;

export function noteSongDirection(direction) {
 pendingDirection = {direction: direction === 'prev' ? 'prev' : 'next', at: Date.now()};
}
/* A host snapshot hint (Previous put the old current entry back at the front of its queue group); never
   overrides an explicit button/list action already noted for this change. */
export function hintSongDirection(direction) {
 if (!pendingDirection) pendingDirection = {direction: direction === 'prev' ? 'prev' : 'next', at: Date.now()};
}
/* Consumes the pending direction on every player change. Without an explicit action or host hint, Previous
   is inferred only when the old current queue entry itself shows up at the front of the new queue; another
   occurrence of the same song has a different entry key, so a real Next or auto-advance stays Next. */
export function takeSongDirection(oldEntryKey, firstQueuedEntryKey) {
 const p = pendingDirection; pendingDirection = null;
 if (p && Date.now() - p.at <= DIRECTION_WINDOW_MS) return p.direction;
 return oldEntryKey != null && firstQueuedEntryKey != null && firstQueuedEntryKey === oldEntryKey ? 'prev' : 'next';
}

function clearPlace(key) {
 const st = placeStates.get(key);
 if (!st) return;
 cancelAnimations(st.animations);
 if (st.timer && typeof clearTimeout === 'function') clearTimeout(st.timer);
 if (st.ghost) removeNode(st.ghost);
 placeStates.delete(key);
}
export function settleSongTransitions() {
 for (const helper of [...activeHelpers]) helper.settle();
 for (const key of [...placeStates.keys()]) clearPlace(key);
 settleBlend();
}
export function settleSongPlace(key) { clearPlace(key); settleBlend(key); }

function startPlaceAnimations(st, nodes, elapsed) {
 cancelAnimations(st.animations);
 st.animations = [];
 if (st.ghost) { removeNode(st.ghost); st.ghost = null; }
 st.nodes = {slot: nodes.slot, cover: nodes.cover, title: nodes.title, artist: nodes.artist};
 const S = SONG_TRANSITION, direction = st.direction, anims = [];
 if (st.key !== 'bar' && st.ghostTemplate && nodes.slot && nodes.cover && elapsed < S.out.delay + S.out.duration) {
  const g = cloneElement(st.ghostTemplate);
  if (g && mountGhost(nodes.slot, nodes.cover, g)) {
   st.ghost = g;
   const a = animateGhost(g, direction, elapsed);
   if (a) {
    const done = () => { removeNode(g); if (st.ghost === g) st.ghost = null; };
    if (a.finished && typeof a.finished.then === 'function') a.finished.then(done).catch(() => {});
    anims.push(a);
   } else { removeNode(g); st.ghost = null; }
  }
 }
 anims.push(...animateNew({cover: nodes.cover, title: nodes.title, artist: nodes.artist}, direction, elapsed, st.key));
 st.animations = anims;
}

function scheduleCleanup(key, st, elapsed) {
 if (st.timer && typeof clearTimeout === 'function') clearTimeout(st.timer);
 const left = Math.max(20, SONG_TRANSITION_TOTAL_MS - elapsed + 150);
 st.timer = setTimeout(() => {
  if (placeStates.get(key) !== st) return;
  if (st.ghost) { removeNode(st.ghost); st.ghost = null; }
  placeStates.delete(key);
 }, left);
 if (st.timer && typeof st.timer.unref === 'function') st.timer.unref();
}

function placeRoot(key) {
 if (key === 'bar') return $('#barNow');
 if (key === 'np') return $('#np');
 if (key === 'fs') return $('#fs');
 return $('#sideCover');
}
export const placeShown = key => isLayoutShown(placeRoot(key));

export function nodesFor(key) {
 if (key === 'bar') return {
  slot: $('#barNow .barcover'),
  cover: $('#barNow .barcover .art:not(.song-ghost)'),
  title: $('#barNow .tl'),
  artist: $('#barNow .ar')
 };
 if (key === 'np') return {
  slot: $('#np'),
  cover: $('#np .bigart:not(.song-ghost):not(.blank):not(.coverfold)'),
  title: $('#np .nptitle h3'),
  artist: $('#np .nptitle .sub')
 };
 if (key === 'fs') return {
  slot: $('#fs .fs-art'),
  cover: $('#fs .fs-art .art:not(.song-ghost):not(.blank)'),
  title: $('#fs .fs-title'),
  artist: $('#fs .fs-by'),
  cards: $('#fs .fs-slots')   // only a crossfade changes them with the text (crossfadeBlend.js)
 };
 return {
  slot: $('#sideCover'),
  cover: $('#sideCover .art:not(.song-ghost)'),
  title: null,
  artist: null
 };
}

/* Call before replacing the song DOM: freezes the old live covers, even mid-animation, only where the
   place is actually laid out on screen. */
export function captureSongTransitionPlaces() {
 return {
  bar: null,   // the bar slides the new song in; it has no old-cover copy
  np: placeShown('np') ? cloneCover($('#np .bigart:not(.song-ghost):not(.blank):not(.coverfold)')) : null,
  side: placeShown('side') ? cloneCover($('#sideCover .art:not(.song-ghost)')) : null,
  // The full-screen Now playing view (player/fullscreen.js) is a place too while it is open.
  fs: placeShown('fs') ? cloneCover($('#fs .fs-art .art:not(.song-ghost):not(.blank)')) : null
 };
}

function runPlace(key, nodes, ghostTemplate, direction, songId) {
 clearPlace(key);
 if (!placeShown(key) || !nodes || (!nodes.cover && !nodes.title && !nodes.artist)) return;
 if (!hasAnimate(nodes.cover) && !hasAnimate(nodes.title) && !hasAnimate(nodes.artist)) return;
 const st = {
  key, songId, direction: direction === 'prev' ? 'prev' : 'next', startedAt: nowMs(),
  animations: [], ghost: null, ghostTemplate, nodes: {slot: nodes.slot, cover: nodes.cover, title: nodes.title, artist: nodes.artist}, timer: 0
 };
 placeStates.set(key, st);
 startPlaceAnimations(st, nodes, 0);
 scheduleCleanup(key, st, 0);
}

/* Call after writing the new song DOM: starts or continues the transition on every visible place. */
export function runSongTransitionPlaces({capture, direction, reduced = false, songId}) {
 for (const key of ['bar', 'np', 'side', 'fs']) {
  if (reduced || !placeShown(key)) { clearPlace(key); continue; }
  runPlace(key, nodesFor(key), capture ? capture[key] : null, direction, songId);
 }
}

/* A non-song-change redraw (for example a playPending update replacing the bar) keeps the running
   transition going on the replacement nodes at the same point in time instead of cutting or restarting it. */
export function resumeSongTransitionPlaces(songId) {
 for (const key of ['bar', 'np', 'side', 'fs']) {
  const st = placeStates.get(key);
  if (!st || st.songId !== songId) continue;
  if (!placeShown(key)) { clearPlace(key); continue; }
  const elapsed = nowMs() - st.startedAt;
  if (elapsed >= SONG_TRANSITION_TOTAL_MS) { clearPlace(key); continue; }
  const nodes = nodesFor(key);
  if (st.nodes.slot === nodes.slot && st.nodes.cover === nodes.cover && st.nodes.title === nodes.title && st.nodes.artist === nodes.artist) continue;
  if (!nodes.cover && !nodes.title && !nodes.artist) { clearPlace(key); continue; }
  startPlaceAnimations(st, nodes, Math.max(0, elapsed));
  scheduleCleanup(key, st, elapsed);
 }
}
