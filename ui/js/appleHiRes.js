import {appleConnected} from './apple.js';
import {send} from './host.js';
import {WIRE, artUrl, cleanHiResArt} from './logic/appleWire.js';
import {artArrived, artBroken, artHtml, hiImgHtml, markArtBroken} from './ui/art.js';

/* ---------- Large Apple Music covers ----------
   Covers arrive as small thumbnails. Where one is shown large (an album or playlist page header, the Now playing cover and
   the sidebar cover) the page asks the host once for the high-resolution form of the local path it already shows; the host
   works out where that comes from itself, so no address ever leaves or enters the page. The answer is another local path,
   laid over the thumbnail and faded in once it has loaded: the thumbnail stays underneath, so nothing flashes, moves or
   breaks, and a failure simply leaves the thumbnail. Playlist cards and sidebar rows ask through a bounded queue so many
   playlist covers sharpen in turn; album cards, song cards and table thumbnails never ask.

   big: thumbnail path -> high-resolution path, newest last (bounded).
   asked: thumbnail path -> how often and when it was asked for (bounded). No answer comes for a failure, nor for a cover that
   newer ones pushed out while songs were skipped, so a cover drawn again later may ask again: at most MAX_HIRES_TRIES times,
   HIRES_RETRY_MS apart. The host remembers real failures and does not download those again.
   pending: message id -> thumbnail path, for the requests still waiting; an answer must name both, or it is dropped.
   loaded: high-resolution paths the page has drawn, so a redraw shows them at once instead of fading them in again.
   renewed: thumbnail paths whose large form failed to load and that were asked for again; a second failure in a row leaves
   the thumbnail, and a load in between clears the mark.
   queued, queuedSet, active, timers: playlist cards and sidebar rows ask through a small bounded queue so many covers on one
   page do not overrun the host's two-slot large-cover pipeline or evict each other's request. A timed-out slot advances
   the queue; a late answer is ignored after its pending entry is dropped.
   Everything is memory only and goes with the account. */
export const MAX_HIRES_KNOWN = 48;
export const MAX_HIRES_ASKED = 160;
export const MAX_HIRES_PENDING = 8;
export const MAX_HIRES_TRIES = 3;
export const HIRES_RETRY_MS = 120000;
export const MAX_HIRES_QUEUED = 64;
export const MAX_HIRES_QUEUE_ACTIVE = 2;
export const HIRES_QUEUE_STEP_MS = 20000;
export const HR = {big: new Map(), asked: new Map(), pending: new Map(), loaded: new Set(), renewed: new Set(), queued: [], queuedSet: new Set(), active: new Set(), timers: new Map()};

const trimSet = (set, max) => { while (set.size > max) set.delete(set.values().next().value); };
const trimMap = (map, max) => { while (map.size > max) map.delete(map.keys().next().value); };

/* The high-resolution path held for the thumbnail at `art`, while it can still be drawn. */
export function hiResOf(art) {
 const hi = HR.big.get(art);
 return hi && !artBroken(hi) ? hi : undefined;
}

const inFlight = a => {
 for (const path of HR.pending.values()) if (path === a) return true;
 return false;
};
const askable = art => {
 const a = artUrl(art);
 if (!a || HR.big.has(a) || artBroken(a) || !appleConnected()) return null;
 const last = HR.asked.get(a), now = Date.now();
 if (last && (last.tries >= MAX_HIRES_TRIES || now - last.at < HIRES_RETRY_MS)) return null;
 return a;
};
function sendRequest(a) {
 const last = HR.asked.get(a);
 HR.asked.delete(a); HR.asked.set(a, {tries: last ? last.tries + 1 : 1, at: Date.now()}); trimMap(HR.asked, MAX_HIRES_ASKED);
 const id = send(WIRE.in.hiResArt, {[WIRE.field.coverUrl]: a});
 if (!Number.isSafeInteger(id)) return null;
 HR.pending.set(id, a); trimMap(HR.pending, MAX_HIRES_PENDING);
 return id;
}

/* Asks the host for the large form of `art` while Apple Music is connected, unless it was asked for recently or often enough. */
export function wantHiRes(art) {
 const a = askable(art);
 if (!a) return false;
 return sendRequest(a) !== null;
}

function settleQueued(id) {
 const active = HR.active.delete(id);
 const timer = HR.timers.get(id);
 if (timer) { clearTimeout(timer); HR.timers.delete(id); }
 if (active) pumpQueue();
 return active;
}
function pumpQueue() {
 if (!appleConnected()) return;
 while (HR.active.size < MAX_HIRES_QUEUE_ACTIVE && HR.queued.length) {
  const a = HR.queued.shift();
  HR.queuedSet.delete(a);
  if (inFlight(a) || !askable(a)) continue;
  const id = sendRequest(a);
  if (id === null) continue;
  HR.active.add(id);
  const timer = setTimeout(() => {
   if (!HR.active.delete(id)) return;
   HR.timers.delete(id);
   if (HR.pending.get(id) === a) HR.pending.delete(id);
   pumpQueue();
  }, HIRES_QUEUE_STEP_MS);
  if (timer && typeof timer.unref === 'function') timer.unref();
  HR.timers.set(id, timer);
 }
}

/* A playlist card or sidebar row cover: same overlay as a large cover, but asked through the bounded queue. */
export function wantPlaylistHiRes(art) {
 const a = askable(art);
 if (!a || HR.queuedSet.has(a) || inFlight(a)) return false;
 if (HR.queued.length + HR.active.size >= MAX_HIRES_QUEUED) return false;
 HR.queued.push(a); HR.queuedSet.add(a);
 pumpQueue();
 return true;
}

/* A large cover's markup: the thumbnail as artHtml draws it, with its high-resolution layer when the page has one, and a
   request for it when not. `shown` is false for a surface the layout hides (Now
   playing turned off or squeezed out by a narrow window): it still draws a layer it already has, but asks for nothing, so a
   hidden cover never takes the host's download slot. It asks once it is drawn shown. */
export function bigArtHtml(src, cls = '', shown = true) {
 const art = artUrl(src && src.art);
 if (!art || artBroken(art)) return artHtml(src, cls);
 if (shown) wantHiRes(art);
 const hi = hiResOf(art);
 return artHtml(src, cls, {big: true, hi, hiShown: !!hi && HR.loaded.has(hi)});
}

/* A playlist card or sidebar row cover: the same thumbnail and overlay markup, with its high-resolution request queued so
   a full page of playlists can all sharpen in turn without flooding the host. */
export function playlistArtHtml(src, cls = '', shown = true) {
 const art = artUrl(src && src.art);
 if (!art || artBroken(art)) return artHtml(src, cls);
 if (shown) wantPlaylistHiRes(art);
 const hi = hiResOf(art);
 return artHtml(src, cls, {big: true, hi, hiShown: !!hi && HR.loaded.has(hi)});
}

/* The host's answer. A request the page no longer waits for (an earlier account, or pushed out by newer ones) is ignored, and
   so is one that names another path. The layer is added to the covers on screen that still show that thumbnail; one that
   moved on to another song or page simply has no match. */
export function onAppleHiResArt(p) {
 const m = cleanHiResArt(p);
 if (!m || HR.pending.get(m.request) !== m.art) return;
 HR.pending.delete(m.request);
 const wasQueued = HR.active.has(m.request);
 if (!appleConnected()) { if (wasQueued) settleQueued(m.request); return; }
 artArrived(m.hiRes);
 HR.big.delete(m.art); HR.big.set(m.art, m.hiRes); trimMap(HR.big, MAX_HIRES_KNOWN);
 attachHiRes(m.art, m.hiRes);
 if (wasQueued) settleQueued(m.request);
}

function attachHiRes(art, hi) {
 if (typeof document === 'undefined' || typeof document.querySelectorAll !== 'function') return;
 for (const el of document.querySelectorAll('.art[data-big]')) {
  if (el.getAttribute('data-big') !== art || el.querySelector('img.hi')) continue;
  el.insertAdjacentHTML('beforeend', hiImgHtml(hi, HR.loaded.has(hi)));
 }
}

const isHiImg = t => !!(t && t.tagName === 'IMG' && t.classList && t.classList.contains('hi'));

/* A high-resolution layer finished loading: once decoded (a 3000 px cover takes a moment, which would cut into the fade) it
   fades in over the thumbnail, or appears at once under reduced motion, where transitions are off. */
export function onHiResLoad(e) {
 const t = e && e.target;
 if (!isHiImg(t)) return;
 const hi = t.getAttribute('src');
 for (const [art, path] of HR.big) {
  if (path !== hi) continue;
  HR.loaded.add(hi); trimSet(HR.loaded, MAX_HIRES_KNOWN);
  HR.renewed.delete(art);
 }
 const show = () => { t.classList.add('in'); };
 if (typeof t.decode === 'function') t.decode().then(show, show); else show();
}

/* A high-resolution layer failed (the host dropped it from memory): the layer goes and the thumbnail beneath stays. The page
   asks once more for that cover the next time it is drawn; after a second failure in a row it keeps the thumbnail. */
export function onHiResError(e) {
 const t = e && e.target;
 if (!isHiImg(t)) return;
 const hi = t.getAttribute('src');
 if (typeof t.remove === 'function') t.remove();
 markArtBroken(hi);
 HR.loaded.delete(hi);
 for (const [art, path] of HR.big) {
  if (path !== hi) continue;
  HR.big.delete(art);
  if (!HR.renewed.has(art)) { HR.renewed.add(art); trimSet(HR.renewed, MAX_HIRES_ASKED); HR.asked.delete(art); }
 }
}

/* Load and error do not bubble, so one capturing listener each sees every layer, wherever it is drawn. */
export function installHiRes(root) {
 root.addEventListener('load', onHiResLoad, true);
 root.addEventListener('error', onHiResError, true);
}

/* The account went (sign-out, another account, the connection ended): nothing it asked for or got is kept. */
export function dropHiRes() {
 for (const timer of HR.timers.values()) clearTimeout(timer);
 HR.timers.clear(); HR.queued.length = 0; HR.queuedSet.clear(); HR.active.clear();
 HR.big.clear(); HR.asked.clear(); HR.pending.clear(); HR.loaded.clear(); HR.renewed.clear();
}
