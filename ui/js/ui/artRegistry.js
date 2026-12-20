import {send} from '../host.js';
import {WIRE, cleanArtBindings, cleanArtState} from '../logic/appleWire.js';
import {artPath} from '../logic/clean.js';
import {fsOpen, fsQueueOpen} from '../player/fullscreen.js';
import {UP_NEXT_CAP, npShown, onPlayerChange, upRowHtml, upShown} from '../player/nowplaying.js';
import {recoverBrokenArt} from '../appleBrowse.js';
import {S, song} from '../state.js';
import {artArrived, artBroken, artHtml, markArtBroken, settleArt, songCover} from './art.js';
import {$, $$} from './dom.js';
import {artFailed} from '../views/index.js';

/* ---------- Covers of the player ----------
   The host names the cover of every Apple song in the queue by an opaque token and says where it stands: held at a local path,
   on its way, or not to be had. This module keeps those records, lays a cover on the Up next rows, the player bar, Now playing,
   the sidebar cover, full screen and the mini player as it comes, and reports one that could not be shown. Only the picture
   changes: rows, buttons, focus, scroll and a drag stay as they are.

   tokens: token -> {token, revision, state, path, missed}. entries: queue entry key -> token. Both belong to one host
   generation, which changes with the account. held: the songs that draw a cover from here.
   asked: the tokens the page asked for because their rows are on screen past the first 25; the host keeps the first 25 by
   itself, whether or not anything shows them. Everything is memory only. */
export const MAX_ENTRIES = 1024;
export const MAX_BATCH = 64;
/* A row that scrolled away keeps its cover this long, so scrolling back and forth asks for nothing. */
export const RELEASE_MS = 1000;
const SYNC_MS = 100;
export const ART = {
 gen: null, tokens: new Map(), entries: new Map(), held: new Set(),
 sub: Math.floor(Math.random() * 0xffffffff), seq: 0, asked: new Map(), timer: 0
};

function forget() { ART.tokens.clear(); ART.entries.clear(); }
const queueEntries = () => [S.cur, ...S.up].filter(Boolean);

/* Takes one record in. Returns the paths that can be drawn again though they had failed. */
function take(r) {
 if (r.state === 'stale') { ART.tokens.delete(r.token); ART.asked.delete(r.token); return; }
 const known = ART.tokens.get(r.token);
 if (known && r.revision < known.revision) return;
 // The host sends the path of a picture it holds: that clears an earlier failure, and the next failure is told again.
 const path = r.state === 'ready' ? r.path : undefined;
 if (path && artBroken(path)) { artArrived(path); ART.revived = true; }
 else if (path && known && known.missed) ART.revived = true;
 ART.tokens.set(r.token, {token: r.token, revision: r.revision, state: r.state, path, missed: undefined});
}

/* Gives every Apple song of the queue the cover of its entry and takes it from songs that left. True when a song draws
   another picture now. */
export function settleQueueArt() {
 const paths = new Map();
 for (const e of queueEntries()) {
  const rec = ART.tokens.get(ART.entries.get(e.key));
  if (rec && rec.path && !paths.has(e.song)) paths.set(e.song, rec.path);
 }
 let changed = false;
 for (const id of new Set([...paths.keys(), ...ART.held])) {
  const s = song(id), path = paths.get(id);
  if (path) ART.held.add(id); else ART.held.delete(id);
  if (!s || !s.apple) continue;
  const before = s.art;
  s.boundArt = path;
  settleArt(s);
  if (s.art !== before) changed = true;
 }
 return changed;
}

function afterRecords() {
 settleQueueArt();
 // A repaint, not playback: a pending Previous or Next keeps its direction, and covers that did not change stay as they are.
 onPlayerChange({repaintOnly: true});
 const revived = ART.revived; ART.revived = false;
 // A list on the page that drew the placeholder for the same song draws its picture again too.
 if (revived && $$('#view [data-song]').some(el => ART.held.has(el.dataset.song))) artFailed();
 scheduleDemand();
}

export function onArtBindings(p) {
 const m = cleanArtBindings(p);
 if (!m) return;
 if (m.generation !== ART.gen) { forget(); ART.asked.clear(); ART.gen = m.generation; }
 else if (m.reset) forget();
 for (const {entry, art} of m.items) {
  take(art);
  ART.entries.delete(entry); ART.entries.set(entry, art.token);
 }
 while (ART.entries.size > MAX_ENTRIES) ART.entries.delete(ART.entries.keys().next().value);
 const live = new Set(ART.entries.values());
 for (const token of ART.tokens.keys()) if (!live.has(token)) ART.tokens.delete(token);
 afterRecords();
}

export function onArtState(p) {
 const m = cleanArtState(p);
 if (!m || m.generation !== ART.gen) return;
 let retry = 0;
 for (const r of m.items) {
  if (!ART.tokens.has(r.token)) continue;
  // The host had no room, or every try failed: a row still on screen asks again once the host says it may.
  if (r.retryMs && ART.asked.delete(r.token)) retry = Math.max(retry, r.retryMs);
  if (r.state === 'deferred' && r.retryMs) continue;
  take(r);
 }
 afterRecords();
 if (retry) wait(retry);
}

/* The account went: nothing of it is drawn from here any more. */
export function dropArtRegistry() {
 forget(); ART.asked.clear(); ART.gen = null;
 settleQueueArt();
}

/* ---------- Drawing a cover in place ---------- */
const base = el => typeof el.querySelector === 'function' ? el.querySelector('img:not(.hi)') : null;
const drawn = el => { const img = base(el); return (img ? img.getAttribute('src') : 'svg') + '|' + (el.getAttribute('data-big') || ''); };
/* Puts the picture of `html` (a cover's own markup) into the cover `el`. False when the page has no such element to patch; the
   caller then draws its part again. */
export function patchCover(el, html) {
 if (!el || typeof el.replaceChildren !== 'function') return false;
 const box = document.createElement('template');
 box.innerHTML = html;
 const next = box.content && box.content.firstElementChild;
 if (!next) return false;
 if (drawn(el) === drawn(next)) return true;
 const big = next.getAttribute('data-big');
 if (big) el.setAttribute('data-big', big); else el.removeAttribute('data-big');
 el.replaceChildren(...next.childNodes);
 return true;
}
/* The covers of the Up next rows under `root`. False when the rows on screen are not the first ones of the queue. */
export function patchRows(root) {
 const rows = root && typeof root.querySelectorAll === 'function' ? [...root.querySelectorAll('.uprow')] : [];
 if (!rows.length) return !S.up.length;
 return rows.every((row, i) => S.up[i] && row.dataset.song === S.up[i].song && patchCover(row.querySelector('.art'), artHtml(songCover(S.up[i].song))));
}

/* ---------- A cover that fails to load ----------
   One capturing listener on the document sees every picture, since error does not bubble. The views keep their own handling of
   their own pictures; here the host is told once per path, and the player's covers fall back at once, all that show it. */
const CLONES = '.song-ghost, .coverfold, .coverfly, .dd-card';
export function reportMiss(path) {
 const bound = [...ART.tokens.values()].filter(r => r.path === path);
 if (!bound.length || bound.some(r => r.missed === path)) return false;
 for (const r of bound) r.missed = path;
 send(WIRE.in.artMiss, {generation: ART.gen, token: bound[0].token, revision: bound[0].revision, art_url: path});
 return true;
}
function redrawWithout() {
 for (const e of queueEntries()) { const s = song(e.song); if (s && s.apple) settleArt(s); }
 onPlayerChange({repaintOnly: true});
}
export function onArtError(e) {
 const t = e && e.target;
 if (!t || t.tagName !== 'IMG' || typeof t.closest !== 'function' || !t.closest('.art') || t.classList.contains('hi') || t.closest(CLONES)) return;
 const path = artPath(t.getAttribute('src'));
 if (!path) return;
 reportMiss(path);
 // The view's or the sidebar list's own listener runs after this one, marks the path and draws its list again.
 if (t.closest('#view, #pllist')) { queueMicrotask(() => { if (artBroken(path)) redrawWithout(); }); return; }
 if (markArtBroken(path)) {
  recoverBrokenArt(path);
  if ($$('#view img, #pllist img').some(img => img.getAttribute('src') === path)) artFailed();
 }
 redrawWithout();
}

/* ---------- Rows past the first 25 ---------- */
const listsOnScreen = () => [npShown() ? $('#np .uplist') : null, fsOpen() && fsQueueOpen() ? $('#fs .fs-uplist') : null].filter(Boolean);
/* Near its end the list draws the next 25 rows, so the whole queue can be reached by scrolling. */
function grow(list) {
 const which = list.classList.contains('fs-uplist') ? 'fs' : 'np', count = list.querySelectorAll('.uprow').length;
 if (count >= S.up.length || count < UP_NEXT_CAP || list.classList.contains('drag-on')) return;
 if (list.scrollTop + 2 * list.clientHeight < list.scrollHeight) return;
 const more = S.up.slice(count, count + UP_NEXT_CAP);
 list.insertAdjacentHTML('beforeend', more.map((e, i) => upRowHtml(e, count + i, S.up)).join(''));
 upShown[which] = count + more.length;
}
/* token -> 'visible' or 'near' (within one list height of what is on screen). */
function onScreen() {
 const want = new Map();
 for (const list of listsOnScreen()) {
  if (typeof list.querySelectorAll !== 'function') continue;
  const box = list.getBoundingClientRect(), height = box.bottom - box.top;
  if (!(height > 0)) continue;
  [...list.querySelectorAll('.uprow')].forEach((row, i) => {
   const token = i >= UP_NEXT_CAP && S.up[i] ? ART.entries.get(S.up[i].key) : undefined;
   if (!token || !ART.tokens.has(token)) return;
   const r = row.getBoundingClientRect();
   if (r.bottom > box.top && r.top < box.bottom) want.set(token, 'visible');
   else if (r.bottom > box.top - height && r.top < box.bottom + height && !want.has(token)) want.set(token, 'near');
  });
 }
 return want;
}
function wait(ms) {
 const t = setTimeout(syncDemand, ms);
 if (t && typeof t.unref === 'function') t.unref();
 return t;
}
export function syncDemand(now = Date.now()) {
 clearTimeout(ART.timer); ART.timer = 0;
 if (ART.gen === null) return;
 const want = onScreen(), add = [], remove = [];
 let later = false;
 for (const [token, visibility] of want) {
  const known = ART.asked.get(token);
  if (!known || known.visibility !== visibility) add.push({token, revision: ART.tokens.get(token).revision, visibility});
  else known.gone = 0;
 }
 for (const [token, known] of ART.asked) {
  if (want.has(token)) continue;
  if (!known.gone) known.gone = now;
  if (now - known.gone >= RELEASE_MS) remove.push(token); else later = true;
 }
 while (add.length || remove.length) {
  const adds = add.splice(0, MAX_BATCH), removes = remove.splice(0, MAX_BATCH - adds.length);
  const id = send(WIRE.in.artDemand, {generation: ART.gen, subscription: ART.sub, sequence: ++ART.seq, add: adds, remove: removes});
  if (!Number.isSafeInteger(id)) return;
  for (const {token, visibility} of adds) ART.asked.set(token, {visibility, gone: 0});
  for (const token of removes) ART.asked.delete(token);
 }
 if (later) ART.timer = wait(RELEASE_MS);
}
export function scheduleDemand() {
 if (ART.gen === null || (!ART.asked.size && S.up.length <= UP_NEXT_CAP)) return;
 clearTimeout(ART.timer);
 ART.timer = wait(SYNC_MS);
}
export function onListScroll(e) {
 const t = e && e.target;
 if (!t || !t.classList || !t.classList.contains('uplist')) return;
 grow(t);
 scheduleDemand();
}

export function installArtRegistry(root) {
 root.addEventListener('error', onArtError, true);
 root.addEventListener('scroll', onListScroll, {capture: true, passive: true});
}
