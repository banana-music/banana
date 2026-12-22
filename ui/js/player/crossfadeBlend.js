import {S, position, seekDrag} from '../state.js';
import {cloneCover, hasAnimate, nodesFor, placeShown, removeNode} from './songTransition.js';

/* While one local song fades into the next, its cover fades into the next cover for as long as the sound does, and the title and
   artist change once around the middle. The host makes the next song current at the first mixed sample and says how long the mix
   is (S.fadeMs), so the position of that song is the clock: there is no timer and no frame loop here. The page already holds the
   new song; copies of the old cover and text lie on top of it and leave. Places are the ones of songTransition.js.
   In full screen the blurred background fades with the cover, and the cards under the controls change with the text. */
export const BLEND = {
 minMs: 800,        // a shorter mix keeps the ordinary song change
 easing: 'cubic-bezier(.22, 1, .36, 1)', y: 8,
 textMs: 470,       // the whole change of the text: out, then title and artist in, as on an ordinary song change
 textOut: {duration: 260, delay: 0}, titleIn: {duration: 380, delay: 40}, artistIn: {duration: 380, delay: 90}, cardsIn: {duration: 380, delay: 40},
 lateMs: 240,       // the least time a cover that loaded late gets
 endMs: 220,        // what is left of the old cover when the mix is cut short
 driftMs: 250
};
const KEYS = ['bar', 'np', 'side', 'fs'], LINES = ['title', 'artist', 'cards'];
let run = null;
export const blendRunning = () => !!run;
export const canBlend = () => S.fadeMs >= BLEND.minMs && position() < S.fadeMs - BLEND.endMs;

const html = el => el ? el.innerHTML : '';
function copyText(el) {
 if (!el || typeof el.cloneNode !== 'function') return null;
 const copy = el.cloneNode(true);
 copy.classList.add('song-ghost');
 copy.setAttribute('aria-hidden', 'true');
 copy.removeAttribute('data-fs');
 // The old artist's link still works with the mouse while the name is shown; the keyboard only finds the new one.
 for (const link of copy.querySelectorAll('button, a')) link.setAttribute('tabindex', '-1');
 return {copy, html: html(el), width: el.parentNode ? el.parentNode.offsetWidth || 0 : 0, height: el.offsetHeight || 0};
}

/* Before the redraw: the old covers and lines wherever they are on screen. */
export function captureBlend() {
 const out = new Map();
 for (const key of KEYS) {
  if (!placeShown(key)) continue;
  const nodes = nodesFor(key), copy = cloneCover(nodes.cover);
  out.set(key, {cover: copy && {copy, html: html(nodes.cover)}, title: copyText(nodes.title), artist: copyText(nodes.artist), cards: copyText(nodes.cards)});
 }
 if (placeShown('fs')) out.back = captureBack();
 return out;
}

function play(el, frames, timing, at) {
 if (!hasAnimate(el)) return null;
 const a = el.animate(frames, timing);
 a.currentTime = Math.max(0, at);
 if (!S.playing && !run.ending) a.pause();
 return a;
}
/* Play on. One whose time is already over ends: play() alone would start it again from the old song. */
const go = a => { const end = a.effect && a.effect.getComputedTiming().endTime; if (end && (a.currentTime || 0) >= end) a.finish(); else a.play(); };
const stop = a => { if (a) { try { a.cancel(); } catch { /* already gone */ } } };
/* `f` once `a` has run to its end, unless it was cancelled or this blend is over. */
function after(a, f) {
 const mine = run;
 if (a && a.finished) a.finished.then(() => { if (run === mine) f(); }, () => {});
}

function dropCover(place) {
 if (!place.cover) return;
 stop(place.cover.anim); removeNode(place.cover.copy); place.cover = null;
}
function dropLine(place, name) {
 const line = place[name];
 if (!line) return;
 stop(line.out); stop(line.in); removeNode(line.copy);
 place[name] = null;
 if (line.parent && !LINES.some(other => place[other] && place[other].parent === line.parent)) line.parent.style.position = line.parent.style.minWidth = '';
}
function dropPlace(key) {
 const place = run && run.places.get(key);
 if (!place) return;
 dropCover(place); LINES.forEach(name => dropLine(place, name));
 tidy();
}
function tidy() {
 if (!run) return;
 for (const [key, place] of run.places) if (!place.cover && !LINES.some(name => place[name])) run.places.delete(key);
 if (!run.places.size && !run.back) run = null;
}

const coverReady = cover => {
 const img = cover && typeof cover.querySelector === 'function' ? cover.querySelector('img:not(.hi)') : null;
 return !img || img.complete || img.closest('.song-ghost') ? null : img;
};
/* Lays the old cover inside the box of the new one, so it follows every resize, and starts its fade once the new picture can be
   seen: until then the old one stays whole, so nothing blinks. */
function layCover(place, nodes, now) {
 const c = place.cover;
 if (!c) return;
 if (!nodes.cover) return dropCover(place);
 if (c.copy.parentNode !== nodes.cover) nodes.cover.appendChild(c.copy);
 if (c.anim) return;
 const img = coverReady(nodes.cover);
 if (img && !run.ending) {
  if (c.waits !== img) {
   c.waits = img;
   const mine = run, ready = () => { if (run === mine && place.cover === c && c.waits === img) { c.waits = null; startCover(place); } };
   img.addEventListener('load', ready, {once: true}); img.addEventListener('error', ready, {once: true});
  }
  return;
 }
 startCover(place, now);
}
function startCover(place, now = position()) {
 const c = place.cover;
 c.from = now;
 c.anim = play(c.copy, [{opacity: 1}, {opacity: 0}], {duration: Math.max(BLEND.lateMs, run.ms - now), easing: 'linear', fill: 'both'}, 0);
 if (!c.anim) return dropCover(place);
 after(c.anim, () => { dropCover(place); tidy(); });
}

function layLine(place, name, el, now) {
 const line = place[name];
 if (!line) return;
 if (!el || !el.parentNode) return dropLine(place, name);
 const parent = el.parentNode;
 // The box is only as wide as the new text: it keeps the old width until the old text has gone.
 if (line.parent !== parent || line.copy.parentNode !== parent) {
  line.parent = parent;
  parent.style.position = 'relative';
  if (name !== 'cards') parent.style.minWidth = 'min(' + line.width + 'px, 100%)';
  parent.appendChild(line.copy);
 }
 Object.assign(line.copy.style, {position: 'absolute', margin: '0', left: '0', right: '0', top: el.offsetTop + 'px'});
 if (!line.out) {
  line.out = play(line.copy, [{opacity: 1, transform: 'none'}, {opacity: 0, transform: 'translateY(' + -BLEND.y + 'px)'}],
   {...BLEND.textOut, delay: run.textAt, easing: BLEND.easing, fill: 'both'}, now);
  if (!line.out) return dropLine(place, name);
 }
 if (line.el !== el) {
  stop(line.in);
  line.el = el;
  const spec = BLEND[name + 'In'];
  // Cards of another height keep the old one until they change, so the column does not move at the start.
  const grow = name === 'cards' && line.height !== el.offsetHeight ? [{height: line.height + 'px'}, {height: el.offsetHeight + 'px'}] : [{}, {}];
  line.in = play(el, [{opacity: 0, transform: 'translateY(' + BLEND.y + 'px)', ...grow[0]}, {opacity: 1, transform: 'none', ...grow[1]}],
   {duration: spec.duration, delay: run.textAt + spec.delay, easing: BLEND.easing, fill: 'backwards'}, now);
  after(line.in, () => { dropLine(place, name); tidy(); });
 }
}

/* ---------- The background of full screen ----------
   Each of its blurred copies gets the old picture on top of the new one, and only that picture's opacity moves: the blur, the
   drift and the breath stay the ones that run anyway. The glow around the cover changes colour the same way. */
let backdrop = () => null;
/* fullscreenMotion.js draws that background and says here what it is made of. */
export const useBackdrop = f => { backdrop = f; };
const OLD = 'fs-old song-ghost', HELD = 'fs-old fs-held';
function captureBack() {
 const b = backdrop();
 return b && b.copies.length ? {cover: b.cover, glow: b.glow, olds: b.copies.map(c => [...c.children])} : null;
}
function startBack(old) {
 const b = old && backdrop();
 if (!b || b.cover === old.cover || !b.copies.length || !b.art) return null;
 const olds = b.copies.map((copy, k) => {
  const el = document.createElement('div');
  el.className = OLD;
  el.append(...old.olds[k]);
  copy.appendChild(el);
  return el;
 });
 const glow = document.createElement('div');
 glow.className = 'fs-oldglow song-ghost';
 glow.style.setProperty('--fs-glow', old.glow);
 return {copies: b.copies, art: b.art, olds, glow, anims: [], from: null};
}
const backAnims = (back, from, timing) => [
 ...[...back.olds, back.glow].map(el => play(el, [{opacity: from}, {opacity: 0}], timing, 0)),
 play(back.art, [{opacity: 1 - from}, {opacity: 1}], {...timing, pseudoElement: '::before'}, 0)
].filter(Boolean);
/* Like the cover: the old picture stays whole until the new one is there. */
function layBack(now) {
 const back = run.back;
 if (!back) return;
 const b = backdrop();
 if (!b || b.art !== back.art) return dropBack();
 if (back.glow.parentNode !== back.art) back.art.prepend(back.glow);
 if (back.from !== null) return;
 if (!back.copies.every(c => c.children.length > 1)) {
  if (!back.wait && hasAnimate(back.art)) { back.wait = back.art.animate([{opacity: 0}, {opacity: 0}], {duration: 1, fill: 'both', pseudoElement: '::before'}); back.wait.pause(); }
  return;
 }
 back.from = now;
 back.anims = backAnims(back, 1, {duration: Math.max(BLEND.lateMs, run.ms - now), easing: 'linear', fill: 'both'});
 stop(back.wait); back.wait = null;
 if (!back.anims.length) return dropBack();
 after(back.anims[0], () => { dropBack(); tidy(); });
}
function dropBack() {
 const back = run && run.back;
 if (!back) return;
 run.back = null;
 back.anims.forEach(stop); stop(back.wait); removeNode(back.glow);
 // With no new picture yet the old one stays the background until it comes.
 back.olds.forEach((el, k) => { if (back.copies[k].children.length > 1) removeNode(el); else el.className = HELD; });
}

function lay(now) {
 layBack(now);
 for (const [key, place] of [...run.places]) {
  if (!placeShown(key)) { dropPlace(key); if (!run) return; continue; }
  const nodes = nodesFor(key);
  layCover(place, nodes, now);
  for (const name of LINES) layLine(place, name, nodes[name], now);
 }
 tidy();
}

/* After the redraw: what differs between the old and the new song starts to change. */
export function startBlend(capture, songId) {
 settleBlend();
 const now = position(), places = new Map();
 for (const [key, old] of capture) {
  const nodes = nodesFor(key), place = {};
  if (old.cover && nodes.cover && html(nodes.cover) !== old.cover.html) {
   const {copy} = old.cover;
   Object.assign(copy.style, {inset: '0', width: '100%', height: '100%'});
   place.cover = {copy};
  }
  for (const name of LINES) if (old[name] && nodes[name] && html(nodes[name]) !== old[name].html) place[name] = old[name];
  places.set(key, place);
 }
 run = {songId, ms: S.fadeMs, textAt: Math.max(0, (S.fadeMs - BLEND.textMs) / 2), places, back: startBack(capture.back), ending: false};
 lay(now);
}

const running = f => {
 if (run.back) for (const a of run.back.anims) f(a, run.back.from);
 for (const place of run.places.values()) {
  if (place.cover && place.cover.anim) f(place.cover.anim, place.cover.from);
  for (const name of LINES) if (place[name]) for (const a of [place[name].out, place[name].in]) if (a) f(a, 0);
 }
};
/* Every later player change of the same song: a redraw gets the copies back, Pause holds the blend, Play goes on, and the
   song's own position corrects a clock that ran away. A mix that is over or was cut short ends it. */
export function syncBlend(songId = run && run.songId) {
 if (!run) return;
 if (run.songId !== songId) return settleBlend();
 const now = position();
 if (!run.ending && !S.fadeMs) endBlend(now);
 if (!run) return;
 lay(now);
 if (!run || run.ending || seekDrag) return;
 running((a, from) => {
  const ahead = (a.currentTime || 0) - (now - from);
  // One that has run out stays so, unless the clock goes back to before its end: the old text then has to come back.
  if (a.playState === 'finished' && ahead <= BLEND.driftMs) return;
  if (Math.abs(ahead) > BLEND.driftMs) a.currentTime = Math.max(0, now - from);
  if (S.playing) { if (a.playState === 'paused') go(a); } else if (a.playState !== 'paused') a.pause();
 });
}
/* The mix stopped (a seek, Crossfade switched off, another device) or simply ran out: the old cover goes from where it is and
   a text that has not changed yet changes now. */
function endBlend(now) {
 run.ending = true;
 const back = run.back;
 if (back && back.from !== null) {
  const opacity = +getComputedStyle(back.olds[0]).opacity, was = back.anims;
  back.anims = backAnims(back, opacity, {duration: BLEND.endMs, easing: 'linear', fill: 'both'});
  was.forEach(stop);
  after(back.anims[0], () => { dropBack(); tidy(); });
 }
 for (const place of run.places.values()) {
  const c = place.cover;
  if (c) {
   const opacity = getComputedStyle(c.copy).opacity;
   stop(c.anim); c.waits = null;
   c.anim = play(c.copy, [{opacity}, {opacity: 0}], {duration: BLEND.endMs, easing: 'linear', fill: 'both'}, 0);
   after(c.anim, () => { dropCover(place); tidy(); });
  }
  for (const name of LINES) if (place[name]) for (const a of [place[name].out, place[name].in]) {
   if (!a) continue;
   a.currentTime = Math.max(run.textAt, a.currentTime || 0);
   go(a);
  }
 }
}
/* A skip in the middle copies the covers as they look: the copy inside one keeps the opacity it has now. */
export function holdBlend() {
 if (!run) return;
 for (const {cover} of run.places.values()) if (cover) cover.copy.style.opacity = getComputedStyle(cover.copy).opacity;
 // The background keeps the mix until the picture of the next song is there.
 const back = run.back;
 if (!back) return;
 run.back = null;
 const opacity = getComputedStyle(back.olds[0]).opacity;
 back.anims.forEach(stop); stop(back.wait); removeNode(back.glow);
 for (const el of back.olds) { el.style.opacity = opacity; el.className = HELD; }
}
/* At once, on the new song: reduced motion, a cover that moves, another song. With a key only that place, and the background
   goes on: it is behind whatever full screen shows. */
export function settleBlend(key) {
 if (!run) return;
 for (const k of key ? [key] : [...run.places.keys()]) dropPlace(k);
 if (!key) { dropBack(); run = null; }
}
/* A resize moves the lines the copies lie on. */
export const refitBlend = () => { if (run) lay(position()); };
if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') window.addEventListener('resize', refitBlend, {passive: true});
