import {appleConnected} from './apple.js';
import {send} from './host.js';
import {WIRE, artUrl, cleanHiResArt} from './logic/appleWire.js';
import {artArrived, artBroken, artHtml, hiImgHtml, markArtBroken} from './ui/art.js';

/* ---------- Large Apple Music covers ----------
   Covers arrive as small thumbnails. Where one is shown large (an album or playlist page header, the Now playing cover and
   the sidebar cover) the page asks the host once for the high-resolution form of the local path it already shows; the host
   works out where that comes from itself, so no address ever leaves or enters the page. The answer is another local path,
   laid over the thumbnail and faded in once it has loaded: the thumbnail stays underneath, so nothing flashes, moves or
   breaks, and a failure simply leaves the thumbnail. Small surfaces (sidebar playlist rows, 72 px playlist tiles, table
   thumbnails, album and song cards) never ask: their 300 px thumbnails already cover their box and asking large would
   flood the host's four-cover store and push out the large covers on screen.

   big: thumbnail path -> high-resolution path, newest last (bounded).
   asked: thumbnail path -> how often and when it was asked for (bounded). No answer comes for a failure, nor for a cover that
   newer ones pushed out while songs were skipped, so a cover drawn again later may ask again: at most MAX_HIRES_TRIES times,
   HIRES_RETRY_MS apart. The host remembers real failures and does not download those again.
   pending: message id -> thumbnail path, for the requests still waiting; an answer must name both, or it is dropped.
   loaded: high-resolution paths the page has drawn, so a redraw shows them at once instead of fading them in again.
   renewed: thumbnail paths whose large form failed to load and that were asked for again; a second failure in a row leaves
   the thumbnail, and a load in between clears the mark.
   Everything is memory only and goes with the account. */
export const MAX_HIRES_KNOWN = 48;
export const MAX_HIRES_ASKED = 160;
export const MAX_HIRES_PENDING = 8;
export const MAX_HIRES_TRIES = 3;
export const HIRES_RETRY_MS = 120000;
export const HR = {big: new Map(), asked: new Map(), pending: new Map(), loaded: new Set(), renewed: new Set()};

const trimSet = (set, max) => { while (set.size > max) set.delete(set.values().next().value); };
const trimMap = (map, max) => { while (map.size > max) map.delete(map.keys().next().value); };

/* The high-resolution path held for the thumbnail at `art`, while it can still be drawn. */
export function hiResOf(art) {
 const hi = HR.big.get(art);
 return hi && !artBroken(hi) ? hi : undefined;
}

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

/* The host's answer. A request the page no longer waits for (an earlier account, or pushed out by newer ones) is ignored, and
   so is one that names another path. The layer is added to the covers on screen that still show that thumbnail; one that
   moved on to another song or page simply has no match. */
export function onAppleHiResArt(p) {
 const m = cleanHiResArt(p);
 if (!m || HR.pending.get(m.request) !== m.art) return;
 HR.pending.delete(m.request);
 if (!appleConnected()) return;
 artArrived(m.hiRes);
 HR.big.delete(m.art); HR.big.set(m.art, m.hiRes); trimMap(HR.big, MAX_HIRES_KNOWN);
 attachHiRes(m.art, m.hiRes);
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
 HR.big.clear(); HR.asked.clear(); HR.pending.clear(); HR.loaded.clear(); HR.renewed.clear();
}
