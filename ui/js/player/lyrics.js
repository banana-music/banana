import {hasOp, live, send} from '../host.js';
import {keyOk} from '../logic/availability.js';
import {cleanWords} from '../logic/lyricWords.js';
import {motionReduced} from '../motion.js';
import {S, curSong} from '../state.js';
import {esc} from '../ui/dom.js';
import {createPanelMotion, FOCUS} from './lyricsPanel.js';
import {createLyricsTiming, lyricsTime, lyricsTimingKey, whenLyricsOffsetChanges} from './lyricsOffset.js';

/* ---------- Lyrics ----------
   One component draws the lyrics of the song playing, in the Now playing panel and in the full-screen view (lyrics.css sizes
   each). The desktop reads them; the page asks only while a view shows them, once per queue entry.
   Each view keeps its element for good: a panel redraw moves it back into place with its scroll, focus and following state,
   and a new line only moves classes, never the list.
   Synced lyrics follow the clock (lyricsTime(), the song's place moved by its lyrics timing, lyricsOffset.js), so seek, pause
   and Repeat one need nothing of their own. The timing control sits under the lines, outside the list. In the panel the
   lines also slide, fill and wave (lyricsPanel.js). A scroll by hand
   pauses following for a few seconds, or until the current line is scrolled back into reach or a line is clicked. */
export const LYRIC_LINES = 2000, LYRIC_CHARS = 500, ASKS = 3, RETRY_MS = 1500, PING_MS = 1000, FOLLOW_AFTER_MS = 4000, TICK_MS = 150;
/* Where the current line rests, as a share of the view's height, and the band in which a scroll by hand counts as back. */
const REST = .38, BACK = [.2, .6];

/* The song the lyrics belong to: the queue entry (and, for a SoundCloud set that moves between sounds, the sound). */
const song = {key: '', entry: null, status: 'idle', data: null, online: '', asks: 0, timer: 0, version: 0};
const songKey = () => { const s = curSong(); return s && S.cur ? S.cur.key + '|' + (s.sc ? s.sc.sound || '' : '') : ''; };

/* Lyrics from a service are credited under the lines; the listener's own files need no note. */
const CREDITS = {lrclib: 'LRCLIB', appleMusic: 'Apple Music'};
const from = value => Object.hasOwn(CREDITS, value.source) ? {source: value.source} : {};

export function cleanLyrics(value) {
 if (!value || typeof value !== 'object') return null;
 const text = t => typeof t === 'string' ? t.slice(0, LYRIC_CHARS) : '';
 if (Array.isArray(value.synced)) {
  const lines = value.synced.slice(0, LYRIC_LINES).filter(l => l && Number.isFinite(l.atMs) && l.atMs >= 0)
   .map(l => { const line = {atMs: l.atMs, text: text(l.text)}, words = cleanWords(l.words, line.text); return words ? {...line, words} : line; }).sort((a, b) => a.atMs - b.atMs);
  return lines.some(l => l.text) ? {synced: lines, ...from(value)} : null;
 }
 if (Array.isArray(value.plain)) {
  const lines = value.plain.slice(0, LYRIC_LINES).map(text);
  return lines.some(Boolean) ? {plain: lines, ...from(value)} : null;
 }
 return null;
}

/* The index of the line being sung at `ms`: the last one that has started, or -1 before the first. */
export function lineAt(lines, ms) {
 let low = 0, high = lines.length;
 while (low < high) { const mid = (low + high) >> 1; if (lines[mid].atMs <= ms) low = mid + 1; else high = mid; }
 return low - 1;
}

export function lyricsHtml(status, data, lookup = '') {
 if (status === 'idle') return '<p class="lyr-msg">Nothing playing.</p>';
 if (status === 'loading') return lookup === 'searching' ? '<p class="lyr-msg" role="status">Looking for lyrics online.</p>' : '';
 if (!data) return '<p class="lyr-msg" role="status">' + (lookup === 'unreachable' ? 'Couldn\'t reach LRCLIB. Open lyrics again to retry.' : 'No lyrics for this song.') + '</p>';
 // Inside the list, so it follows the last line and not the room left under it.
 const credit = data.source ? '<p class="lyr-from">Lyrics from ' + CREDITS[data.source] + '</p>' : '';
 if (data.synced) return '<div class="lyr-lines">' + data.synced.map((l, i) => '<button class="lyr-line' + (l.text ? '' : ' lyr-gap') + '" data-act="lyricSeek" data-i="' + i + '" data-ms="' + l.atMs + '" tabindex="' + (i ? -1 : 0) + '"' +
  (l.text ? '>' + esc(l.text) : ' aria-label="Instrumental break"><span aria-hidden="true">• • •</span>') + '</button>').join('') + credit + '</div>';
 return '<div class="lyr-lines">' + data.plain.map(t => t ? '<p class="lyr-plain">' + esc(t) + '</p>' : '<p class="lyr-plain lyr-blank"></p>').join('') + credit + '</div>';
}

function ask() {
 song.asks++;
 send('requestLyrics', {entry: song.entry});
 clearTimeout(song.timer);
 // A reply sent while the page was still loading is lost, so ask again a couple of times before giving up.
 song.timer = setTimeout(() => {
  if (song.status !== 'loading') return;
  if (song.asks < ASKS) { ask(); return; }
  song.status = 'ready'; song.version++; redraw();
 }, RETRY_MS);
 if (song.timer && typeof song.timer.unref === 'function') song.timer.unref();
}

/* A window hidden in the tray still counts as visible to the page, so the desktop says when it goes there and comes back. */
let inTray = false;
export const setInTray = value => { inTray = !!value; for (const view of views) view.sync(); };
document.addEventListener('banana:tray-hidden', () => setInTray(true));
document.addEventListener('banana:tray-shown', () => setInTray(false));
// A hidden window stops the panel's frame loop, and coming back starts it.
document.addEventListener('visibilitychange', () => { for (const view of views) view.sync(); });

/* The app answers on its own when a lookup ends. Asking again while lyrics are on screen covers a lost answer. */
function ping() {
 clearTimeout(song.timer);
 song.timer = setTimeout(() => {
  if (song.status !== 'loading' || song.online !== 'searching') return;
  if (views.some(v => v.visible())) send('requestLyrics', {entry: song.entry});
  ping();
 }, PING_MS);
 if (song.timer && typeof song.timer.unref === 'function') song.timer.unref();
}

/* Starts over when the song changed since the lyrics were last asked for. */
function want() {
 const key = songKey();
 if (key === song.key) return;
 clearTimeout(song.timer);
 Object.assign(song, {key, entry: key ? S.cur.key : null, status: key ? 'ready' : 'idle', data: null, online: '', asks: 0, version: song.version + 1});
 if (key && live && hasOp('requestLyrics') && keyOk(song.entry)) { song.status = 'loading'; ask(); }
}

export function onLyrics(p) {
 if (!p || song.status === 'idle' || p.entry !== song.entry) return;
 clearTimeout(song.timer);
 const before = song.status + song.online, had = !!song.data;
 song.data = cleanLyrics(p.lyrics);
 // While the app looks online a second answer follows, so nothing is asked again meanwhile.
 song.online = p.online === 'searching' || p.online === 'unreachable' ? p.online : '';
 song.status = song.online === 'searching' && !song.data ? 'loading' : 'ready';
 if (song.status === 'loading') ping();
 // The same "still looking" again changes nothing on screen, and a redraw would have a screen reader repeat it.
 if (!had && !song.data && before === song.status + song.online) return;
 song.version++;
 redraw();
}

/* ---------- Views ---------- */
function createView(variant) {
 let el = null, timing = null, on = false, drawn = -1, current = -2, following = true, away = false, resume = 0, kept = null;
 const synced = () => !!(song.data && song.data.synced);
 // Only the panel's synced lines move (lyricsPanel.js); full screen keeps its own look.
 const motion = variant === 'np' ? createPanelMotion({element: () => el, visible: () => view.visible()}) : null;
 let moves = false, unseen = false;
 const lineNodes = () => typeof el.querySelectorAll === 'function' ? el.querySelectorAll('.lyr-line') : [];
 const nodeAt = i => i >= 0 && typeof el.querySelector === 'function' ? el.querySelector('[data-i="' + i + '"]') : null;
 const focusInside = () => typeof el.contains === 'function' && typeof document !== 'undefined' && el.contains(document.activeElement);

 function scroll(smooth) {
  if (!el) return;
  const node = nodeAt(current);
  const top = node ? Math.max(0, node.offsetTop - el.clientHeight * (moves ? FOCUS : REST) + (moves ? 0 : node.offsetHeight / 2)) : 0;
  // The panel's lines slide by themselves, so its scroll is immediate.
  if (typeof el.scrollTo === 'function') el.scrollTo({top, behavior: smooth && !moves && !motionReduced() ? 'smooth' : 'auto'});
  else el.scrollTop = top;
 }
 function follow(smooth = true) {
  clearTimeout(resume); resume = 0;
  following = true; away = false;
  browsing(false);
  if (moves) { current = -2; sync(smooth); } else scroll(smooth);
 }
 /* While scrolled by hand, the panel's far lines stay readable. */
 function browsing(value) { if (moves) el.classList.toggle('is-browsing', value); }
 function pause() {
  if (!synced()) return;
  following = false;
  browsing(true);
  clearTimeout(resume);
  resume = setTimeout(follow, FOLLOW_AFTER_MS);
  if (resume && typeof resume.unref === 'function') resume.unref();
 }
 /* The panel fades its top edge only while lines are scrolled past it (lyrics.css). */
 function edge() { if (moves) el.classList.toggle('is-scrolled', el.scrollTop > 1); }
 function scrolled() {
  edge();
  if (following) return;
  pause();
  const node = nodeAt(current); if (!node) return;
  const height = el.clientHeight || 1, at = (node.offsetTop + node.offsetHeight / 2 - el.scrollTop) / height;
  // The panel's first lines rest above the band, with the list at its top: there the top is where following would be.
  const back = moves && node.offsetTop <= height * FOCUS ? el.scrollTop <= 1 : at >= BACK[0] && at <= BACK[1];
  if (!back) away = true;
  else if (away) follow();
 }
 function keys(e) {
  if (synced() && lyricsTimingKey(e)) return;
  const line = e.target && typeof e.target.closest === 'function' ? e.target.closest('.lyr-line') : null;
  if (line && ['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(e.key)) {
   e.preventDefault(); e.stopPropagation();
   const all = [...lineNodes()], i = all.indexOf(line);
   const next = all[e.key === 'Home' ? 0 : e.key === 'End' ? all.length - 1 : Math.max(0, Math.min(all.length - 1, i + (e.key === 'ArrowDown' ? 1 : -1)))];
   if (next) { pause(); line.tabIndex = -1; next.tabIndex = 0; next.focus(); }
  } else if (['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End'].includes(e.key)) pause();
 }
 function build() {
  el = document.createElement('div');
  el.className = 'lyrics lyrics-' + variant;
  el.setAttribute('role', 'region');
  el.setAttribute('aria-label', 'Lyrics');
  el.addEventListener('wheel', pause, {passive: true});
  el.addEventListener('touchmove', pause, {passive: true});
  // A press on the view itself, not on a line, is the scrollbar or the gap beside the words.
  el.addEventListener('pointerdown', e => { if (e.target === el) pause(); });
  el.addEventListener('scroll', scrolled, {passive: true});
  el.addEventListener('keydown', keys);
  timing = createLyricsTiming('lyr-timing-' + variant);
  hookTiming();
  // A wider panel, another zoom or a window that shows the panel again wraps the lines differently.
  if (typeof ResizeObserver === 'function') new ResizeObserver(() => { if (on && following) scroll(false); }).observe(el);
 }
 function draw() {
  if (drawn === song.version) return;
  drawn = song.version;
  const focused = focusInside();
  el.innerHTML = lyricsHtml(song.status, song.data, song.online);
  // Synced lines are the tab stop themselves; plain text takes focus so the keyboard can scroll it.
  el.tabIndex = synced() ? -1 : 0;
  el.classList.toggle('is-synced', synced());
  if (motion) {
   const nodes = synced() ? [...lineNodes()] : [];
   moves = nodes.length > 0 && nodes.length === song.data.synced.length;
   el.classList.toggle('is-moving', moves);
   el.classList.toggle('is-browsing', false);
   el.classList.toggle('is-scrolled', false);
   if (moves) motion.prepare(nodes, song.data.synced); else motion.clear();
  }
  current = -2; following = true; away = false;
  clearTimeout(resume); resume = 0;
  el.scrollTop = 0;
  if (focused && typeof el.focus === 'function') el.focus({preventScroll: true});
 }
 function sync(smooth = true) {
  if (timing) {
   const had = timing.focused();
   timing.update(on && synced());
   // A song without synced lyrics hides the control: its focus goes to the lyrics.
   if (had && !timing.shown && typeof el.focus === 'function') el.focus({preventScroll: true});
  }
  if (!on || !synced()) { if (motion) motion.stop(); return; }
  // Nobody sees the panel's lines slide under the full screen view or in a hidden window. Back in sight they stand at the line
  // that is sung by then.
  if (moves && !view.visible()) { motion.stop(); unseen = true; return; }
  if (unseen) { unseen = false; smooth = false; current = -2; }
  const lines = song.data.synced, i = lineAt(lines, lyricsTime());
  if (i === current) { if (moves) motion.update(); return; }
  current = i;
  const focused = focusInside(), at = i >= 0 ? lines[i].atMs : -1;
  // Lines that share a time, such as a line and its translation, light up together.
  lineNodes().forEach((node, k) => {
   const hit = i >= 0 && lines[k].atMs === at;
   node.classList.toggle('is-now', hit);
   if (hit) node.setAttribute('aria-current', 'true'); else node.removeAttribute('aria-current');
   if (!focused) node.tabIndex = k === Math.max(0, i) ? 0 : -1;
  });
  if (!moves) { if (following) scroll(smooth); return; }
  let from = i;
  while (from > 0 && lines[from - 1].atMs === at) from--;
  motion.change(from, i, smooth, following ? () => scroll(false) : null);
 }

 const view = {
  get element() { return el; },
  get timing() { return timing; },
  get on() { return on; },
  get following() { return following; },
  /* On screen: open, and not in a hidden panel or window, or behind the full screen view. */
  visible() {
   if (inTray || !on || !el || (typeof document !== 'undefined' && document.visibilityState === 'hidden')) return false;
   // Full screen leaves the panel laid out underneath it and makes it inert.
   if (typeof el.closest === 'function' && el.closest('[inert]')) return false;
   return typeof el.getClientRects !== 'function' || el.getClientRects().length > 0;
  },
  /* Before the host's markup is replaced: remember the scroll and focus the move would lose. */
  keep() {
   if (!on || !el) return;
   kept = {top: el.scrollTop, focus: focusInside() || timing.focused() ? document.activeElement : null};
  },
  /* Shows the view inside `host`, asking for the lyrics if the song is new. */
  mount(host) {
   if (!el) build();
   if (host && typeof host.appendChild === 'function' && el.parentNode !== host) {
    host.appendChild(el);
    host.appendChild(timing.element);
    if (kept) { el.scrollTop = kept.top; if (kept.focus) kept.focus.focus({preventScroll: true}); }
   }
   kept = null;
   const opened = !on;
   on = true;
   if (opened) {
    // A song that had none may have got a .lrc file since: ask once more when lyrics are opened.
    if (song.status === 'ready' && !song.data) song.key = '';
    current = -2; following = true;
   }
   want();
   draw();
   sync(false);
   tick();
  },
  hide() {
   on = false; kept = null;
   if (timing) timing.update(false);
   if (motion) motion.stop();
   clearTimeout(resume); resume = 0; following = true;
   tick();
  },
  update() { if (on && el) { draw(); sync(); } },
  sync,
  follow() { if (on) { current = -2; following = true; away = false; clearTimeout(resume); if (el) browsing(false); sync(); } }
 };
 return view;
}

export const panelLyrics = createView('np'), fullLyrics = createView('fs');
const views = [panelLyrics, fullLyrics];
/* What the song playing has, for a view that draws it itself (fullscreenLyrics.js). */
export const lyricsNow = () => ({status: song.status, data: song.data, version: song.version});
const watchers = new Set();
export const whenLyricsChange = f => { watchers.add(f); };
function redraw() { for (const view of views) view.update(); for (const f of watchers) f(); }
/* A new timing moves the current line at once, also while paused. Hooked when the first view is built, not while the modules
   load. */
let hooked = false;
function hookTiming() {
 if (hooked) return;
 hooked = true;
 whenLyricsOffsetChanges(() => { for (const view of views) view.sync(); for (const f of watchers) f(); });
}

let clock = 0;
/* The clock runs only while a view is open: it moves the highlight to the next line. */
function tick() {
 const open = views.some(v => v.on);
 if (open && !clock) {
  clock = setInterval(() => { for (const view of views) view.sync(); }, TICK_MS);
  if (clock && typeof clock.unref === 'function') clock.unref();
 } else if (!open && clock) { clearInterval(clock); clock = 0; }
}

/* Online lyrics were turned on or off: a song shown without lyrics is asked about again. */
export function lyricsSettingChanged() {
 if (song.data) return;
 song.key = '';
 syncLyrics();
}

/* Called with every player change (a new song, a seek, pause). Cheap and silent while no view shows lyrics. */
export function syncLyrics() {
 if (!views.some(v => v.on)) return;
 want();
 redraw();
}
/* A clicked line moved the song: every view follows again. */
export function followLyrics() { for (const view of views) view.follow(); }
