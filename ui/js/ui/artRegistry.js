import {paintQueue} from '../selection.js';
import {send} from '../host.js';
import {WIRE, cleanArtBindings, cleanArtPage, cleanArtState} from '../logic/appleWire.js';
import {artPath} from '../logic/clean.js';
import {fsOpen, fsQueueOpen} from '../player/fullscreen.js';
import {UP_NEXT_CAP, npShown, onPlayerChange, upCoverHtml, upMoreHtml, upRowHtml, upShown} from '../player/nowplaying.js';
import {AP, setThumb} from '../apple.js';
import {AA} from '../appleArtist.js';
import {AB, artItem, colOf, pageRegion, syncAppleSidebar} from '../appleBrowse.js';
import {shelfCards} from '../browse/responses.js';
import {route} from '../router.js';
import {Lib, S, song} from '../state.js';
import {artArrived, artBroken, artHtml, fadeCover, markArtBroken, settleArt, goneArt, tokenArt} from './art.js';
import {$, $$} from './dom.js';
import {menuDrawn} from './menu.js';
import {artFailed, artNamed, watchCover} from '../views/index.js';

/* ---------- Covers of the player ----------
   The host names the cover of every Apple song in the queue by an opaque token and says where it stands: held at a local path,
   on its way, or not to be had. This module keeps those records, lays a cover on the Up next rows, the player bar, Now playing,
   the sidebar cover, full screen and the mini player as it comes, and reports one that could not be shown. Only the picture
   changes: rows, buttons, focus, scroll and a drag stay as they are.

   tokens: token -> {token, revision, state, path, missed}. entries: queue entry key -> token. Both belong to one host
   generation, which changes with the account. held: the songs that draw a cover from here.
   asked: the tokens the page asked for because their rows are on screen past the first 25; the host keeps the first 25 by
   itself, whether or not anything shows them. Everything is memory only.
   spots: token -> the things on the pages that draw this cover (a card, an album, an artist's picture, a song). The host names
   them after each page (appleArtPage); nothing is downloaded until a cover is on screen. */
export const MAX_ENTRIES = 1024;
/* More than two lists of 2,000 songs, six of 200, eight artist pages and eight searches can name at once. */
export const MAX_SPOTS = 8192;
export const MAX_BATCH = 64;
/* A row that scrolled away keeps its cover this long, so scrolling back and forth asks for nothing. */
export const RELEASE_MS = 1000;
const SYNC_MS = 100;
export const ART = {
 gen: null, tokens: new Map(), entries: new Map(), spots: new Map(), held: new Set(),
 sub: Math.floor(Math.random() * 0xffffffff), seq: 0, asked: new Map(), timer: 0
};

/* Parts of the page that draw covers away from where a scroll would show them (the genre tiles of Home sit below the shelves)
   say which tokens they want ahead of time, as `near`: each source returns tokens, and is asked whenever demand is worked out.
   A source that wants a cover only after its token is named is told when a page names covers (`pageHooks`, with the tokens). */
export const demandSources = new Set();
export const pageHooks = new Set();
/* Told whenever what is on screen may have changed: a draw, a scroll, more rows or another song. */
export const demandHooks = new Set();

function forget() { ART.entries.clear(); prune(); }
function forgetAll() { ART.tokens.clear(); ART.entries.clear(); ART.spots.clear(); tokenArt.clear(); goneArt.clear(); settleQueueArt(true); }
/* Keeps the records of the covers a queue entry or a page still names. */
function prune() {
 while (ART.spots.size > MAX_SPOTS) ART.spots.delete(ART.spots.keys().next().value);
 const live = new Set(ART.entries.values());
 for (const token of ART.tokens.keys()) if (!live.has(token) && !ART.spots.has(token)) { ART.tokens.delete(token); tokenArt.delete(token); goneArt.delete(token); }
 return live;
}
const queueEntries = () => [S.cur, ...S.up].filter(Boolean);

const GONE = ['absent', 'rejected', 'failed'];
/* Takes one record in. Returns the paths that can be drawn again though they had failed. */
function take(r) {
 if (r.state === 'stale') { ART.tokens.delete(r.token); ART.spots.delete(r.token); ART.asked.delete(r.token); tokenArt.delete(r.token); goneArt.delete(r.token); return; }
 const known = ART.tokens.get(r.token);
 if (known && r.revision < known.revision) return;
 // The host sends the path of a picture it holds: that clears an earlier failure, and the next failure is told again.
 const path = r.state === 'ready' ? r.path : undefined;
 if (path && artBroken(path)) { artArrived(path); ART.revived = true; }
 else if (path && known && known.missed) ART.revived = true;
 ART.tokens.set(r.token, {token: r.token, revision: r.revision, state: r.state, path, missed: undefined});
 if (path) tokenArt.set(r.token, path); else tokenArt.delete(r.token);
 if (GONE.includes(r.state)) goneArt.add(r.token); else goneArt.delete(r.token);
}

/* Gives every Apple song of the queue the cover of its entry. A song that left keeps it as its thumbnail when no page brought
   it one: a song that came through a Mash has no other, and Jump back in shows it next. With `drop` (another account, or
   none) it goes. True when a song draws another picture now. */
export function settleQueueArt(drop = false) {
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
  if (!path && !drop && !s.thumb && s.boundArt && !artBroken(s.boundArt)) s.thumb = s.boundArt;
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
 if (m.generation !== ART.gen) { forgetAll(); ART.asked.clear(); ART.gen = m.generation; }
 else if (m.reset) forget();
 for (const {entry, art} of m.items) {
  take(art);
  ART.entries.delete(entry); ART.entries.set(entry, art.token);
 }
 while (ART.entries.size > MAX_ENTRIES) ART.entries.delete(ART.entries.keys().next().value);
 prune();
 afterRecords();
}

/* ---------- Covers of the pages ---------- */
const songOf = (ids, id) => [...ids].map(x => Lib.songs.get(x)).find(s => s && s.apple && s.identity && s.identity.catalog === id);
/* What a slot of a page the page still holds is drawn from, as [object, field]; a song keeps it as its thumbnail. */
function spotsOf(page, slot) {
 const out = [];
 if (page.kind === 'browse') {
  if (page.generation !== AB.gen) return out;
  for (const entry of AB.cols.values()) {
   const c = entry.collection;
   if (!c || c.key !== page.collection.key || c.revision !== page.collection.revision) continue;
   const it = artItem(entry, {artKey: slot.key, resourceId: slot.id});
   if (it) out.push([it.kind === 'song' ? Lib.songs.get(it.sid) : it, 'art']);
  }
 } else if (page.kind === 'search') {
  for (const e of AP.cache.values()) if (e.id === page.query) out.push([songOf(e.ids, slot.id), 'art']);
 } else {
  for (const e of AA.cache.values()) {
   if (e.id !== page.request || e.state !== 'done') continue;
   if (slot.role === 'song') out.push([songOf(e.songs, slot.id), 'art']);
   else if (slot.role === 'album') for (const al of [e.latest, ...e.albums]) { if (al && al.id === slot.id) out.push([al, 'art']); }
   else if (slot.role === 'similar') out.push([e.similar.find(x => x.id === slot.id), 'art']);
   else if (slot.id === e.key) out.push([e, slot.role === 'artist' ? 'art' : slot.role]);
  }
 }
 return out.filter(([target]) => target);
}
/* Puts the cover of `token` where its spots keep it. A cover that is not held now leaves the last one there: it is drawn
   until it fails. */
function settleSpots(token) {
 const path = tokenArt.get(token);
 for (const [target, field] of ART.spots.get(token) || []) {
  target[field + 'Token'] = token;
  if (!path) continue;
  if (target.apple && target.identity) setThumb(target, path); else target[field] = path;
 }
}
// A refresh replaces card objects. Another cached page may still show the same cover.
// Build this index only when a token has an earlier, different target in this batch.
function cachedPictures() {
 // The sidebar still draws its last successful read when a refresh clears entry.items.
 const pictures = new Set(AB.sideLast);
 for (const entry of AB.cols.values()) {
  for (const item of entry.items) {
   if (item.kind === 'shelf') for (const child of shelfCards(item)) pictures.add(child);
   else pictures.add(item);
  }
 }
 for (const artist of AA.cache.values()) {
  if (artist.state !== 'done') continue;
  pictures.add(artist);
  pictures.add(artist.latest);
  for (const album of artist.albums) pictures.add(album);
  for (const similar of artist.similar) pictures.add(similar);
 }
 return pictures;
}

export function onArtPage(p) {
 const m = cleanArtPage(p);
 if (!m) return;
 const reset = m.generation !== ART.gen;
 if (reset) { forgetAll(); ART.asked.clear(); ART.gen = m.generation; }
 const told = [], songs = new Set();
 let pictures;
 for (const {slot, art} of m.items) {
  const spots = spotsOf(m.page, slot);
  if (!spots.length) continue;
  take(art);
  if (art.state === 'stale') continue;
  const known = (ART.spots.get(art.token) || []).filter(([target, field]) => {
   if (spots.some(([t, f]) => t === target && f === field)) return false;
   if (target.apple && target.identity) return Lib.songs.get(target.id) === target;
   pictures ??= cachedPictures();
   return pictures.has(target);
  });
  const targets = known.concat(spots);
  ART.spots.delete(art.token); ART.spots.set(art.token, targets);
  for (const [target] of targets) if (target.apple && target.identity) songs.add(target.id);
  settleSpots(art.token);
  told.push(art.token);
 }
 const bound = prune();
 if (!told.length) return;
 for (const hook of pageHooks) hook(told);
 // A page can change a player cover through a shared token or a song thumbnail.
 if (reset || ART.revived || told.some(token => bound.has(token)) ||
     (songs.size && queueEntries().some(e => songs.has(e.song)))) afterRecords();
 else scheduleDemand();
 // The drawn covers may not carry their token yet: the page is drawn again once. A long list only gets the names.
 const named = nameSongs(m.page, told);
 lay(told);
 if (!named) artNamed();
}
/* Gives the rows of the Apple Music library the names of their covers, so many hundreds of rows are not drawn again. */
function nameSongs(page, tokens) {
 const entry = colOf('librarySongs'), c = entry?.collection;
 if (page.kind !== 'browse' || c?.key !== page.collection.key || pageRegion(entry) === null) return false;
 const names = new Map(tokens.flatMap(token => ART.spots.get(token).map(([target]) => [target.id, token])));
 for (const row of $$('#view .atable tr[data-song]')) {
  const token = names.get(row.dataset.song);
  if (token) row.querySelector('.art').setAttribute('data-art', token);
 }
 return true;
}
/* Lays covers that arrived on what the pages draw of them, only the picture. A large cover is drawn again, for its large
   form, and so is the page when `redraw` says so. */
function lay(tokens, redraw = false) {
 const changed = new Set(tokens);
 for (const el of $$('#view .art[data-art], #view .art[data-art-copy], .findstage .art[data-art], #qSuggest .art[data-art], #pllist .art[data-art], #menu .art[data-art]')) {
  const copy = el.getAttribute('data-art-copy'), token = copy || el.getAttribute('data-art');
  if (!changed.has(token)) continue;
  const path = tokenArt.get(token), img = base(el), now = img ? img.getAttribute('src') : null;
  if (!path || artBroken(path) || now === path) continue;
  // A genre tile cover is a small picture that takes no tint, so it is not sampled, and neither is a Top picks copy.
  const plain = !!copy || el.classList.contains('gcart'), old = img ? null : el.cloneNode?.(true);
  if (el.getAttribute('data-big') || el.classList.contains('cover') || !patchCover(el, artHtml({art: path}, '', {tint: !plain}))) { redraw = true; continue; }
  if (!plain) watchCover(base(el));
  fadeCover(el, old);
 }
 syncAppleSidebar(true);
 if (redraw) artFailed();
}

export function onArtState(p) {
 const m = cleanArtState(p);
 if (!m || m.generation !== ART.gen) return;
 let retry = 0;
 const changed = [];
 for (const r of m.items) {
  if (!ART.tokens.has(r.token)) continue;
  // The host had no room, or every try failed: a row still on screen asks again once the host says it may.
  if (r.retryMs && ART.asked.delete(r.token)) retry = Math.max(retry, r.retryMs);
  if (r.state === 'deferred' && r.retryMs) continue;
  take(r);
  settleSpots(r.token);
  changed.push(r.token);
 }
 afterRecords();
 if (changed.some(token => ART.spots.has(token))) lay(changed, headerArt().some(token => (tokenArt.has(token) || goneArt.has(token)) && changed.includes(token)));
 if (retry) wait(retry);
}

/* The account went: nothing of it is drawn from here any more. */
export function dropArtRegistry() {
 forgetAll(); ART.asked.clear(); ART.gen = null;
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
 return rows.every((row, i) => S.up[i] && row.dataset.song === S.up[i].song && patchCover(row.querySelector('.art'), upCoverHtml(S.up[i], i)));
}

/* ---------- A cover that fails to load ----------
   One capturing listener on the document sees every picture, since error does not bubble. The host is told once per path, and
   every cover that shows it falls back at once. A cover the host did not name (a local album) just falls back. */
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
 // A small copy that fails: the whole picture loads in its place.
 if (t && t.srcset) { t.removeAttribute('srcset'); return; }
 if (!t || t.tagName !== 'IMG' || typeof t.closest !== 'function' || !t.closest('.art') || t.classList.contains('hi') || t.closest(CLONES)) return;
 const path = artPath(t.getAttribute('src'));
 if (!path) return;
 reportMiss(path);
 if (markArtBroken(path) && (t.closest('#view, .findstage, #pllist') || $$('#view img, #pllist img').some(img => img.getAttribute('src') === path))) artFailed();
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
 list.insertAdjacentHTML('beforeend', more.map((e, i) => upRowHtml(e, count + i, S.up)).join('') + upMoreHtml(count + more.length));
 upShown[which] = count + more.length;
 paintQueue();
}
/* The banner and the logo of the artist page on screen. The page draws them only once they are held, so no cover on it names
   their tokens before that. */
function headerArt() {
 const artist = route.name === 'appleArtist' ? AA.cache.get(route.id) : null;
 return artist ? [artist.bannerToken, artist.logoToken].filter(token => ART.tokens.has(token)) : [];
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
 for (const source of demandSources) for (const token of source()) if (ART.tokens.has(token) && !want.has(token)) want.set(token, 'near');
 for (const token of headerArt()) want.set(token, 'visible');
 for (const root of [$('#view'), $('.findstage .view'), $('#pllist'), $('#menu')]) {
  if (!ART.spots.size || !root || typeof root.querySelectorAll !== 'function') continue;
  const all = root.getBoundingClientRect(), top = Math.max(all.top, 0), bottom = Math.min(all.bottom, innerHeight), height = bottom - top;
  if (!(height > 0)) continue;
  for (const el of root.querySelectorAll('.art[data-art]')) {
   const token = el.getAttribute('data-art');
   if (!ART.tokens.has(token) || want.get(token) === 'visible') continue;
   const r = el.getBoundingClientRect();
   if (!(r.bottom > r.top)) continue;
   const beside = r.right <= all.left || r.left >= all.right;
   if (r.bottom > top && r.top < bottom && !beside) want.set(token, 'visible');
   else if (r.bottom > top - height && r.top < bottom + height && r.right > all.left - all.width && r.left < all.right + all.width) want.set(token, 'near');
  }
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
  const known = ART.asked.get(token), {revision} = ART.tokens.get(token);
  // An item that got another picture is asked for again: the host took the first request for the old one only.
  if (!known || known.visibility !== visibility || known.revision !== revision) add.push({token, revision, visibility});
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
  for (const {token, revision, visibility} of adds) ART.asked.set(token, {visibility, revision, gone: 0});
  for (const token of removes) ART.asked.delete(token);
 }
 if (later) ART.timer = wait(RELEASE_MS);
}
export function scheduleDemand() {
 for (const hook of demandHooks) hook();
 if (ART.gen === null || (!ART.asked.size && !ART.spots.size && S.up.length <= UP_NEXT_CAP)) return;
 clearTimeout(ART.timer);
 ART.timer = wait(SYNC_MS);
}
export function onListScroll(e) {
 const t = e && e.target;
 if (!t || t.nodeType === 3) return;
 if (t.classList && t.classList.contains('uplist')) grow(t);
 scheduleDemand();
}

export function installArtRegistry(root) {
 root.addEventListener('error', onArtError, true);
 root.addEventListener('scroll', onListScroll, {capture: true, passive: true});
 menuDrawn.add(scheduleDemand);
}
