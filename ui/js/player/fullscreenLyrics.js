import {fslLayers} from '../logic/fullscreenLyricsMotion.js';
import {focusLines} from '../logic/fullscreenLyricsLines.js';
import {wordLayer} from '../logic/lyricWords.js';
import {motionReduced, whenMotionReduced} from '../motion.js';
import {S, curSong} from '../state.js';
import {$} from '../ui/dom.js';
import {lyricsNow, whenLyricsChange} from './lyrics.js';
import {createLyricsTiming, lyricsTime, lyricsTimingKey} from './lyricsOffset.js';

/* ---------- Full screen: lyrics only (design handoff "Banana fullscreen lyrics", 22 December) ----------
   For a song with timed lines the Lyrics button turns this mode on: the cover and the player column part and melt away
   (fullscreen-lyrics.css), and only the line being sung shows, large and centred. fullscreenLyricsMotion.js is the board's own
   motion, a pure function of the song's clock; this module feeds it and writes what it returns.
   Lyrics without times, or none, keep the view of lyrics.js beside the cover, because one line at a time needs times. So do
   SoundCloud songs, whose uploader and logo must stay in sight.
   While the next song's lyrics are on their way the view stays as it is for HOLD_MS, so two songs with timed lines follow each
   other without the player showing in between.
   The song's clock is lyricsTime() (lyricsOffset.js). The mode has its own timing control in the bottom corner, under the
   line's room, and it rests with the top bar. [ and ] move the timing while focus is anywhere in the view but Up next. */
export const HOLD_MS = 1000, IDLE_MS = 2500;
/* The cover and the column are gone this long after the switch (fullscreen-lyrics.css). */
const AWAY_MS = 600;
/* Longer than the first line's wait and way in: a paused song still gets its line, then everything holds still. */
const ENTER_MS = 1300;
/* The board is drawn for 60 frames a second. A faster screen gets 60 to 90 of them, not 240: the rest would only cost power. */
const FRAME_MS = 11;
/* A paused song sends no redraw when it is moved, so the resting line looks this often. */
const REST_MS = 150;
/* The host corrects the song's clock a few times a second. A correction smaller than JUMP_S is worked in over about EASE_S, so
   the wave never steps back; a larger one is a seek. */
const JUMP_S = 0.25, EASE_S = 0.25;
/* The board. A smaller window shows all of it smaller, so no line is cut off; a larger one keeps the sizes. */
export const BOARD = {width: 1920, height: 1080, side: 200, edge: 84, line: 1360, font: 76};

/* view: 'player', 'list' (lyrics.js beside the cover) or 'line' (this mode). */
const V = {root: null, box: null, wanted: false, view: 'player', scenes: [], room: 0, hold: 0, waited: false, away: 0, idle: 0, frame: 0, painted: 0, look: 0, song: 0, read: 0};
export const lineModeOn = () => !!V.root && V.view === 'line';
/* The mode's timing control, made when full screen first opens. */
let timing = null;

const timer = (f, ms) => { const t = setTimeout(f, ms); if (t && typeof t.unref === 'function') t.unref(); return t; };
const part = name => V.root && typeof V.root.querySelector === 'function' ? V.root.querySelector(name) : null;
const setClass = (name, on) => { if (V.root && V.root.classList) V.root.classList.toggle(name, on); };

/* ---------- Which view ---------- */
/* Called by fullscreen.js with every redraw of the open view and when the button is pressed. */
export function syncLineMode(root, wanted) {
 const opened = V.root !== root;
 if (opened) { V.root = root; V.box = part('[data-fs="line"]'); }
 // The view's markup is new each time full screen opens.
 if (!timing) timing = createLyricsTiming('lyr-timing-fsl');
 if (V.box && typeof V.box.appendChild === 'function' && timing.element.parentNode !== V.box) V.box.appendChild(timing.element);
 V.wanted = wanted;
 choose();
 if (opened) watchSize();
}
function choose() {
 if (!V.root) return;
 choosing();
 if (!timing) return;
 const had = timing.focused();
 timing.update(V.view === 'line');
 // Leaving the mode hides the control: its focus goes to the Lyrics button, as the hidden player's does.
 if (had && !timing.shown) { const b = part('[data-act="fsAction"][data-id="lyrics"]'); if (b) b.focus({preventScroll: true}); }
}
function choosing() {
 const {status, data, version} = lyricsNow(), song = curSong();
 if (!V.wanted) { release(); show('player'); return; }
 if (song && song.sc) { release(); show('list'); return; }
 if (data && data.synced) { release(); show('line'); play(data.synced, version); return; }
 leave();
 if (status === 'loading' && !V.waited) {
  if (!V.hold) V.hold = timer(() => { V.hold = 0; V.waited = true; choose(); }, HOLD_MS);
  return;
 }
 if (status !== 'loading') release();
 show('list');
}
function release() { clearTimeout(V.hold); V.hold = 0; V.waited = false; }

function show(view) {
 const was = V.view;
 if (view === was) return;
 V.view = view;
 clearTimeout(V.away); V.away = 0;
 // Coming from the list, its layout stays until the cover and the column are gone, so they never jump.
 if (view === 'line' && was === 'list' && !motionReduced()) V.away = timer(() => { V.away = 0; setClass('lyr', false); }, AWAY_MS);
 else setClass('lyr', view === 'list');
 setClass('fsl', view === 'line');
 const main = part('[data-fs="main"]');
 if (main) {
  if (view === 'line') {
   // The hidden controls take no focus. Whatever had it hands it to the button that brings them back.
   if (typeof main.contains === 'function' && main.contains(document.activeElement)) { const b = part('[data-act="fsAction"][data-id="lyrics"]'); if (b) b.focus({preventScroll: true}); }
   main.setAttribute('inert', ''); main.setAttribute('aria-hidden', 'true');
  } else { main.removeAttribute('inert'); main.removeAttribute('aria-hidden'); }
 }
 if (view === 'line') stir(); else { clearTimeout(V.idle); V.idle = 0; setClass('fsl-idle', false); leave(); }
}

/* ---------- Scenes ----------
   One scene is one song's lines from the moment the mode turned on until its last line has left. A scene that was told to
   leave runs on by itself, so a skip, a pause or a new song never cuts a line off. */
const active = () => V.scenes.find(s => s.off === null);
function play(synced, version) {
 const now = active(), song = curSong(), length = song ? song.durationMs : 0;
 if (now && now.version === version) {
  // The song's length can arrive after its lyrics. Only the last line's end depends on it.
  if (now.length !== length) { now.length = length; now.lines = focusLines(synced, length); }
  wake();
  return;
 }
 leave();
 V.scenes.push({version, length, lines: focusLines(synced, length), on: performance.now(), off: null, at: 0, layers: new Map()});
 wake();
}
function leave() {
 const s = active();
 if (!s) return;
 // From where it was last drawn: the player may already be at another song.
 s.off = performance.now(); s.at = s.drawn ?? lyricsTime() / 1000;
 wake();
}

/* The song's place in seconds, moving evenly while it plays. While the sound waits (`S.held`) it stays where the player says,
   as the lyrics clock does since #474. */
function songClock(now) {
 const told = lyricsTime() / 1000, step = (now - V.read) / 1000, off = told - (V.song + step);
 V.read = now;
 V.song = S.playing && !S.held && step < JUMP_S && Math.abs(off) < JUMP_S ? V.song + step + off * (1 - Math.exp(-step / EASE_S)) : told;
 return V.song;
}

/* The song's clock and the two switches, as the motion wants them. The switches are counted in real time and handed over as
   song positions around now, so they also work while the song is paused and after a seek to before the switch. */
function clockOf(scene, now, song) {
 if (scene.off !== null) { const s = scene.at + (now - scene.off) / 1000; return {s, on: s - (now - scene.on) / 1000, off: scene.at}; }
 return {s: song, on: song - (now - scene.on) / 1000, off: null};
}

function draw(now) {
 const still = motionReduced(), song = songClock(now);
 for (const scene of V.scenes) {
  const {s, on, off} = clockOf(scene, now, song);
  scene.drawn = s;
  const layers = scene.lines.length ? fslLayers(scene.lines, s, on, off, still).map(layer => wordLayer(scene.lines, layer, s, on, off, still)) : [];
  for (const [k, view] of scene.layers) if (!layers.some(l => l.index === k)) { view.el.remove(); scene.layers.delete(k); }
  for (const layer of layers) {
   let view = scene.layers.get(layer.index);
   if (!view) { view = build(scene.lines[layer.index], layer.kind); scene.layers.set(layer.index, view); }
   paint(view, layer);
  }
 }
 V.scenes = V.scenes.filter(scene => scene.off === null || scene.layers.size);
}

/* One loop, only while something moves: a playing song, the first line on its way in, or a line on its way out. */
const moving = now => V.scenes.some(s => s.off !== null || S.playing || now - s.on < ENTER_MS);
function wake() { if (!V.frame && V.root && V.scenes.length && typeof requestAnimationFrame === 'function') V.frame = requestAnimationFrame(tick); }
function tick() {
 V.frame = 0;
 if (!V.root) return;
 const now = performance.now();
 if (now - V.painted < FRAME_MS) { wake(); return; }
 V.painted = now;
 draw(now);
 if (!V.scenes.length) return;
 if (moving(now)) wake(); else rested();
}
function rested() {
 clearTimeout(V.look);
 V.look = timer(() => { if (!V.root || V.frame || !V.scenes.length) return; if (S.playing || lyricsTime() / 1000 !== V.song) wake(); else rested(); }, REST_MS);
}

/* ---------- Drawing a line ---------- */
const node = (tag, className, text) => {
 const el = document.createElement(tag);
 el.className = className;
 if (text !== undefined) el.textContent = text;
 return el;
};
function build(line, kind) {
 const el = node('div', 'fsl-line');
 const said = el.appendChild(node('span', 'fsl-said'));
 // The pieces are for the eye. A screen reader gets the line.
 said.setAttribute('role', 'img');
 if (kind === 'dots') {
  said.setAttribute('aria-label', 'Instrumental');
  said.className = 'fsl-dots';
  const dots = [0, 1, 2].map(() => said.appendChild(node('span', 'fsl-dot')));
  part('[data-fs="linestage"]').appendChild(el);
  return {el, items: dots};
 }
 const {text, words, rtl} = line.split, items = [];
 said.setAttribute('aria-label', text);
 el.dir = rtl ? 'rtl' : 'ltr';
 let run = said;
 for (const word of words) {
  // Words that read the other way keep their own order inside the line.
  const against = word.rtl !== rtl;
  if (against === (run === said)) {
   if (word.spaced) { said.appendChild(node('span', 'fsl-space', ' ')); }
   run = said;
   if (against) { run = said.appendChild(node('span', 'fsl-run')); run.dir = word.rtl ? 'rtl' : 'ltr'; }
  } else if (word.spaced) run.appendChild(node('span', 'fsl-space', ' '));
  const box = run.appendChild(node('span', 'fsl-word'));
  box.setAttribute('aria-hidden', 'true');
  for (const {ch, i, emoji, tall} of word.units) {
   items[i] = box.appendChild(node('span', 'fsl-letter' + (emoji ? ' fsl-emoji' : tall ? ' fsl-tall' : ''), ch));
   items[i].fslFill = emoji ? '' : word.rtl ? '270deg' : '90deg';
  }
 }
 part('[data-fs="linestage"]').appendChild(el);
 const view = {el, items, long: text.length > 90 || words.some(w => w.units.length > 16 || w.units.some(u => u.ch.length > 16))};
 fit(view);
 return view;
}
/* A line that would need more room than there is gets smaller letters. Only a long one is measured, once. */
function fit(view) {
 if (!view.long || !V.room) return;
 let size = BOARD.font;
 view.el.style.fontSize = '';
 while (size > 24 && (view.el.offsetHeight > V.room || view.el.scrollWidth > BOARD.line)) { size = Math.floor(size * 0.92); view.el.style.fontSize = size + 'px'; }
}

/* Writes a style only when it changed: most letters of a line hold still in any one frame. */
function put(el, name, value) {
 const seen = el.fslSeen || (el.fslSeen = {});
 if (seen[name] !== value) { seen[name] = value; el.style[name] = value; }
}
function paint(view, layer) {
 (layer.dots || layer.letters).forEach((f, j) => {
  const el = view.items[j];
  if (!el) return; // A space.
  if (f.background && el.fslFill) put(el, 'backgroundImage', f.background.replace('90deg', el.fslFill));
  put(el, 'opacity', f.opacity.toFixed(3));
  put(el, 'transform', 'translate3d(0, ' + f.ty.toFixed(3) + 'px, 0) scale(' + f.scale.toFixed(3) + ')');
  put(el, 'filter', f.filter);
 });
}

/* ---------- Size ---------- */
function measure() {
 const stage = part('[data-fs="linestage"]');
 if (!V.box || !stage || !V.box.clientWidth) return;
 const w = V.box.clientWidth, h = V.box.clientHeight;
 const scale = Math.min(1, w / BOARD.width, h / BOARD.height);
 V.room = h / scale - 2 * BOARD.edge;
 stage.style.width = (w / scale - 2 * BOARD.side) + 'px';
 stage.style.height = V.room + 'px';
 stage.style.transform = 'scale(' + scale + ') translate(' + BOARD.side + 'px, ' + BOARD.edge + 'px)';
 for (const scene of V.scenes) for (const view of scene.layers.values()) fit(view);
}
let sizes = null;
function watchSize() {
 if (sizes) sizes.disconnect();
 sizes = V.box && typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
 if (sizes) sizes.observe(V.box);
 measure();
}

/* ---------- The top bar while the mode is on ----------
   It and the cursor go after IDLE_MS without a mouse move, a press or a key, and never from under a keyboard focus, an open Up next, a
   menu or a dialog. */
function busy() {
 const top = part('.fs-top'), menu = $('#menu'), queue = part('[data-fs="queue"]');
 return !!(queue && !queue.hidden || menu && !menu.hidden || document.querySelector('dialog[open]') || top && typeof top.querySelector === 'function' && top.querySelector(':focus-visible') || timing && timing.focused());
}
function rest() {
 V.idle = 0;
 if (!lineModeOn()) return;
 if (busy()) { V.idle = timer(rest, 500); return; }
 setClass('fsl-idle', true);
}
function stir() {
 if (!lineModeOn()) return;
 setClass('fsl-idle', false);
 clearTimeout(V.idle); V.idle = timer(rest, IDLE_MS);
}
/* The browser also reports a move when the page changes under a resting pointer. */
let seenX = NaN, seenY = NaN;
document.addEventListener('pointermove', e => {
 if (e.screenX === seenX && e.screenY === seenY) return;
 seenX = e.screenX; seenY = e.screenY;
 stir();
}, {passive: true, capture: true});
// A tap on a touch screen moves nothing.
document.addEventListener('pointerdown', stir, {passive: true, capture: true});
document.addEventListener('keydown', stir, true);
document.addEventListener('focusin', stir, true);
/* [ and ] while the mode is on and focus is in the view. Up next, a dialog over the view and a text field keep the keys. */
export function lineModeKeys(e) {
 if (!lineModeOn() || !e || document.querySelector('dialog[open]')) return false;
 const t = e.target, inside = t && typeof V.root.contains === 'function' && V.root.contains(t);
 const kept = t && typeof t.closest === 'function' && t.closest('#fsQueue, input, textarea, select, [contenteditable]');
 return !!inside && !kept && lyricsTimingKey(e);
}
document.addEventListener('keydown', lineModeKeys);

/* Full screen is closing: everything stops as it is and fades out with the view. clearLineMode wipes it once it is gone. */
export function stopLineMode() {
 if (V.frame) cancelAnimationFrame(V.frame);
 for (const t of [V.hold, V.away, V.idle, V.look]) clearTimeout(t);
 if (sizes) { sizes.disconnect(); sizes = null; }
 if (timing) timing.update(false);
 Object.assign(V, {root: null, box: null, view: 'player', scenes: [], room: 0, hold: 0, waited: false, away: 0, idle: 0, frame: 0, look: 0});
}
export function clearLineMode(root) { if (root.classList) root.classList.remove('lyr', 'fsl', 'fsl-idle', 'fsl-ready'); }
export const lineModeState = () => ({view: V.view, scenes: V.scenes.length, running: !!V.frame});

whenLyricsChange(choose);
whenMotionReduced(wake);
