/* ---------- Covers of liked and recently played SoundCloud songs ----------
   Banana keeps a liked SoundCloud song by its link, title, uploader and length, never its picture. So the page asks the host
   for the cover of each such row that is on screen (or close to it), a few at a time. A cover the page already holds for the
   same link, from the player or a search, is used at once. Everything is memory only. */
import {hasOp, send} from './host.js';
import {artPath, scLink} from './logic/clean.js';
import {Lib, scTrackLink} from './state.js';
import {artArrived, artBroken, artHtml, songCover} from './ui/art.js';
import {demandHooks, patchCover, scheduleDemand} from './ui/artRegistry.js';
import {$, $$} from './ui/dom.js';

export const AT_ONCE = 4;
/* A link that got no cover is tried once more, this much later, and then left with the placeholder. The same wait lies between
   two asks for a picture the host has since dropped. */
export const RETRY_MS = 30000;
const PREFIX = 'scLike:', ROWS = '[data-song^="' + PREFIX + '"], .card[data-song^="sc."]';
/* A song kept by its link names it; one that played in this run, in Jump back in, names its place in the queue. */
const linkOf = id => id.startsWith(PREFIX) ? id.slice(PREFIX.length) : scTrackLink(Lib.songs.get(id));
/* link -> {asked: when a request is out, or 0; at: when the last one ended; fails: answers without a cover} */
const links = new Map();

export function resetScLikeCovers() { links.clear(); }

const usable = s => s && s.art && !artBroken(s.art) ? s.art : undefined;
const inFlight = now => [...links.values()].filter(l => l.asked && now - l.asked < RETRY_MS).length;

function draw(id) {
 for (const row of $$('[data-song="' + CSS.escape(id) + '"]')) {
  const art = row.querySelector?.('.art');
  if (art) patchCover(art, artHtml(songCover(id)));
 }
}

/* The cover of the same song held by another record of the page: the playing entry, one in Up next, or a search result. */
function heldCovers() {
 const held = new Map();
 for (const s of Lib.songs.values()) {
  if (!s.sc || !usable(s)) continue;
  const link = scTrackLink(s);
  if (link) held.set(link, s.art);
 }
 return held;
}

/* The liked rows on screen or within one screen of it. */
function wanted() {
 const rows = [];
 for (const root of [$('#view'), $('.findstage .view')]) {
  if (!root || typeof root.querySelectorAll !== 'function') continue;
  const found = root.querySelectorAll(ROWS);
  if (!found.length) continue;
  const box = root.getBoundingClientRect(), top = Math.max(box.top, 0), bottom = Math.min(box.bottom, innerHeight), height = bottom - top;
  if (!(height > 0)) continue;
  for (const row of found) {
   const r = row.getBoundingClientRect();
   if (r.bottom > r.top && r.bottom > top - height && r.top < bottom + height) rows.push(row.getAttribute('data-song'));
  }
 }
 return new Set(rows);
}

export function syncScLikeCovers(now = Date.now()) {
 let held = null, free = AT_ONCE - inFlight(now);
 for (const id of wanted()) {
  const s = Lib.songs.get(id), link = linkOf(id);
  if (!s || !link || usable(s)) continue;
  held ||= heldCovers();
  if (held.has(link)) { s.art = held.get(link); draw(id); continue; }
  const known = links.get(link);
  if (free <= 0 || (known?.asked && now - known.asked < RETRY_MS)) continue;
  // An ask that was never answered counts like an answer without a cover.
  const fails = (known?.fails || 0) + (known?.asked ? 1 : 0);
  if (fails >= 2 || (known?.at && now - known.at < RETRY_MS) || !hasOp('soundCloudCover') || !scLink(link)) continue;
  if (!Number.isSafeInteger(send('soundCloudCover', {link}))) continue;
  links.set(link, {asked: now, at: 0, fails});
  free--;
 }
}

export function onScLikeCover(payload, now = Date.now()) {
 const link = payload && payload.link, known = links.get(link);
 if (!known) return;
 const path = artPath(payload.art_url), without = [...Lib.songs.values()].filter(s => s.sc && !usable(s) && scTrackLink(s) === link);
 links.set(link, {asked: 0, at: now, fails: path ? known.fails : known.fails + 1});
 if (path) {
  artArrived(path);
  for (const s of without) { s.art = path; draw(s.id); }
 }
 scheduleDemand();
 // The second try must not wait for something else to redraw or scroll the list.
 if (!path && known.fails < 1) unref(setTimeout(() => syncScLikeCovers(), RETRY_MS + 50));
}

/* A pending timer must not keep the Node tests running. */
const unref = t => { if (t && typeof t.unref === 'function') t.unref(); };

let timer = 0;
demandHooks.add(() => {
 if (timer) return;
 timer = setTimeout(() => { timer = 0; syncScLikeCovers(); }, 100);
 unref(timer);
});
