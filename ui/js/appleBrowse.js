import {AP, appleConnected, appleTrackId} from './apple.js';
import {AA} from './appleArtist.js';
import {A, QUEUE_CAP, hasOp, live, send} from './host.js';
import {BROWSE_LINES} from './logic/appleText.js';
import {WIRE, browsePayload, cleanBrowseFailed, cleanBrowsePage, cleanBrowseState, cleanRef, refKey, sameRef} from './logic/appleWire.js';
import {identKey} from './logic/clean.js';
import {backStack, focusView, fwdStack, go, route, setRoute} from './router.js';
import {Lib, S} from './state.js';
import {$} from './ui/dom.js';
import {closeMenu, openMenu} from './ui/menu.js';
import {toast} from './ui/toast.js';
import {renderView} from './views/index.js';

/* ---------- Apple Music Home and list pages: the page side of appleBrowse ----------
   AB.gen is the account generation of the last appleBrowseState, AB.enabled its collection flags. Every collection the page
   reads (a Home feed, a full shelf, an album or playlist) has one entry in AB.cols, keyed by view and detail reference. An entry
   holds its own state, the loaded items in source order and the next cursor the host verified. AB.pending maps the message id
   of each request still waiting to its entry and the generation it was sent in; an id is in there only until its answer, a
   failure or the timeout, so a late answer has nothing to change. Everything here lives in memory only: a sign-out, a new
   account or a new storefront clears it at once, and nothing is written to the page's saved state. */

export const BROWSE_TIMEOUT_MS = 15000;
/* Bounded like the host: at most eight collections, and a list stops offering Load more after eight pages. */
export const COL_LIMIT = 8;
export const MAX_LIST_ITEMS = 200;
export const HOME_FEEDS = ['recommendations', 'recent'];
const ORDERED = ['playlistTracks', 'albumTracks', 'librarySongs'];

export const AB = {gen: null, enabled: null, cols: new Map(), pending: new Map(), songs: new Set(), reg: new Map(), regN: 0, announced: new Set()};

export const colKey = (view, detail) => view + (detail ? ':' + refKey(detail) : '');
export const colOf = (view, detail = null) => AB.cols.get(colKey(view, detail)) || null;
export const browseOn = () => live && appleConnected() && AB.gen !== null && AB.enabled !== null && hasOp(WIRE.in.browse);
export const viewOn = view => browseOn() && AB.enabled[view] === true;
/* Home shows its Apple section only when one of its feeds can be read for the confirmed account. */
export const homeOn = () => HOME_FEEDS.some(viewOn);

/* ---------- Page announcements: one polite region outside the view, so a redraw never reads the page again ---------- */
export function announce(text) {
 const el = $('#announce');
 if (!el) return;
 // The same words twice in a row would not be read again: a trailing no-break space makes them new.
 el.textContent = el.textContent === text ? text + '\u00a0' : text;
}
/* "Loading Apple Music" is said once per region until that region has loaded or failed. */
export function announceLoading(region) {
 if (AB.announced.has(region)) return;
 AB.announced.add(region);
 announce(BROWSE_LINES.loading);
}

/* ---------- Action registry: drawn controls name a short token; a click looks the item up at that moment ---------- */
export function clearReg() { AB.reg.clear(); AB.regN = 0; }
export function reg(x) { const t = 'a' + (++AB.regN); AB.reg.set(t, x); return t; }
const regOf = el => { const t = el && el.dataset ? el.dataset.ai : undefined; return t ? AB.reg.get(t) || null : null; };

/* ---------- Requests ---------- */
function retire(entry) {
 if (!entry) return;
 clearTimeout(entry.timer); entry.timer = 0;
 if (entry.reqId !== null && AB.pending.has(entry.reqId) && AB.pending.get(entry.reqId).entry === entry) AB.pending.delete(entry.reqId);
 entry.reqId = null;
}
function newEntry(view, detail) {
 const key = colKey(view, detail);
 const entry = {key, view, detail, state: 'idle', error: null, items: [], cursor: null, collection: null, more: 'idle', moreError: null, focusFrom: -1, reqId: null, timer: 0, after: [], songs: new Set()};
 AB.cols.delete(key);
 AB.cols.set(key, entry);
 // Least recently used first: Home feeds are touched on every Home draw, so they stay. The rows of a list that goes are
 // dropped with it, unless something still shows or plays them, so the page songs stay bounded with the lists.
 while (AB.cols.size > COL_LIMIT) {
  const [oldest] = AB.cols.keys();
  const gone = AB.cols.get(oldest);
  retire(gone); AB.cols.delete(oldest);
  purgeSongs(gone.songs);
 }
 return entry;
}
function touch(entry) { AB.cols.delete(entry.key); AB.cols.set(entry.key, entry); }

/* Sends one page request for an entry. mode is first, more or refresh. A request already on its way is never sent twice. */
export function request(entry, mode = 'first') {
 if (!entry || !viewOn(entry.view) || entry.reqId !== null) return false;
 if (mode === 'more' && (entry.state !== 'done' || entry.cursor === null)) return false;
 const payload = browsePayload(entry.view, entry.detail, mode === 'more' ? entry.cursor : null, mode === 'refresh');
 if (!payload) return false;
 const id = send(WIRE.in.browse, payload);
 if (!Number.isSafeInteger(id)) {
  if (mode === 'more') { entry.more = 'failed'; entry.moreError = 'unavailable'; } else { entry.state = 'failed'; entry.error = 'unavailable'; }
  return false;
 }
 const gen = AB.gen;
 entry.reqId = id;
 if (mode === 'more') { entry.more = 'loading'; entry.moreError = null; } else { entry.state = 'loading'; entry.error = null; }
 AB.pending.set(id, {entry, gen, mode});
 entry.timer = setTimeout(() => { if (AB.pending.has(id) && AB.pending.get(id).entry === entry) fail(entry, mode, 'timeout'); }, BROWSE_TIMEOUT_MS);
 return true;
}
function fail(entry, mode, code) {
 retire(entry);
 const after = mode === 'more' ? [] : entry.after;
 if (mode === 'more') { entry.more = 'failed'; entry.moreError = code; } else { entry.state = 'failed'; entry.error = code; entry.after = []; }
 repaintFor(entry);
 // A Play or Add to queue from a card was waiting for this list: it says once why nothing happened.
 if (after.length) toast(BROWSE_LINES.listFailed(after[0].title || 'this collection'));
}

/* The entry for a collection, asked for when it has none yet. A failed entry is asked again only by Retry. */
export function ensureCol(view, detail = null) {
 if (!viewOn(view)) return null;
 let entry = colOf(view, detail);
 if (entry) { touch(entry); return entry; }
 entry = newEntry(view, detail);
 request(entry, 'first');
 return entry;
}
export function ensureHome() {
 if (!homeOn()) return;
 let asked = false;
 for (const v of HOME_FEEDS) if (viewOn(v)) { const had = colOf(v); const e = ensureCol(v); if (!had && e && e.state === 'loading') asked = true; }
 if (asked) announceLoading('home');
}
export function retryCol(entry) {
 if (!entry || entry.reqId !== null) return false;
 if (entry.more === 'failed') {
  // A cursor the host no longer holds cannot be retried: the whole list is read again from its first page.
  if (entry.moreError === 'invalidRequest' || entry.moreError === 'stale' || entry.moreError === 'notFound') { entry.items = []; entry.cursor = null; entry.more = 'idle'; return request(entry, 'refresh'); }
  return request(entry, 'more');
 }
 AB.announced.delete(entry.key);
 return request(entry, 'first');
}

/* ---------- Answers ---------- */
const songKey = t => identKey(t.identity);
/* An item's source identity: a position in an ordered list (so a repeated song stays), the recording elsewhere, and the
   typed reference for cards and shelves. */
export function itemKey(it, ordered) {
 if (it.kind === 'song') return ordered ? 'p' + it.position : 's' + songKey(it.track);
 return 'r' + refKey(it.ref);
}
function adopt(it, entry) {
 if (it.kind === 'song') { it.sid = appleTrackId(it.track); AB.songs.add(it.sid); entry.songs.add(it.sid); }
 else if (it.kind === 'shelf') for (const x of it.items) adopt(x, entry);
 return it;
}
const pendingOf = id => AB.pending.has(id) ? AB.pending.get(id) : null;

export function onAppleBrowsePage(p) {
 const page = cleanBrowsePage(p);
 const pend = page && pendingOf(page.id);
 if (!pend) return;
 const {entry, mode} = pend;
 // A page from another account or storefront is never shown: its rows are dropped and the list can be asked again.
 if (!appleConnected() || page.generation !== AB.gen || pend.gen !== AB.gen) { fail(entry, mode, 'stale'); return; }
 if (page.view !== entry.view || !sameRef(page.detail, entry.detail)) { fail(entry, mode, 'unavailable'); return; }
 if (mode === 'more' && entry.collection && (entry.collection.key !== page.collection.key || entry.collection.revision !== page.collection.revision)) { fail(entry, mode, 'stale'); return; }
 retire(entry);
 const ordered = ORDERED.includes(entry.view);
 const seen = new Set(mode === 'more' ? entry.items.map(it => itemKey(it, ordered)) : []);
 const fresh = [];
 for (const it of page.items) { const k = itemKey(it, ordered); if (seen.has(k)) continue; seen.add(k); fresh.push(adopt(it, entry)); }
 entry.collection = page.collection;
 if (mode === 'more') {
  const room = Math.max(0, MAX_LIST_ITEMS - entry.items.length), added = fresh.slice(0, room);
  entry.focusFrom = added.length ? entry.items.length : -1;
  entry.items = entry.items.concat(added);
  // A page that added nothing is no verified progress: Load more goes away instead of asking for the same page again.
  entry.cursor = added.length && entry.items.length < MAX_LIST_ITEMS ? page.cursor : null;
  entry.more = 'idle'; entry.moreError = null;
  announce(added.length ? added.length + (added.length === 1 ? ' item' : ' items') + ' added' : 'No more items');
 } else {
  entry.items = fresh.slice(0, MAX_LIST_ITEMS);
  entry.cursor = page.cursor;
  entry.state = 'done'; entry.error = null; entry.more = 'idle'; entry.moreError = null; entry.focusFrom = -1;
 }
 const after = entry.after; entry.after = [];
 repaintFor(entry);
 if (mode === 'more') focusRow(entry);
 for (const run of after) run(entry);
}
export function onAppleBrowseFailed(p) {
 const f = cleanBrowseFailed(p);
 const pend = f && pendingOf(f.id);
 if (!pend) return;
 const {entry, mode} = pend;
 fail(entry, mode, !appleConnected() || f.generation !== AB.gen || pend.gen !== AB.gen ? 'stale' : f.code);
}

/* A new generation voids every page, cursor, handle and pending request of the old one. */
export function onAppleBrowseState(p) {
 const st = cleanBrowseState(p);
 if (!st) return;
 if (st.generation !== AB.gen) { dropBrowse(); AB.gen = st.generation; }
 AB.enabled = st.enabled;
 leaveDeadRoutes();
 if (route.name === 'home' || route.name === 'appleList') renderView({keepFocus: true});
}

/* Clears every Apple Music page, pending request, list and row the account gave. */
export function dropBrowse() {
 for (const entry of AB.cols.values()) retire(entry);
 AB.cols.clear(); AB.pending.clear(); AB.announced.clear();
 clearReg();
 purgeSongs();
}
/* Browse rows become page songs so the existing queue path can play them. They go with the account, or with the list that
   was evicted, unless the queue, a search, an artist page or another loaded list still shows the same recording. */
function purgeSongs(ids = null) {
 const keep = new Set();
 if (S.cur) keep.add(S.cur.song);
 for (const e of S.up) keep.add(e.song);
 for (const e of AP.cache.values()) for (const id of e.ids || []) keep.add(id);
 for (const e of AA.cache.values()) for (const id of e.songs || []) keep.add(id);
 for (const e of AB.cols.values()) for (const id of e.songs) keep.add(id);
 for (const id of ids ? [...ids] : [...AB.songs]) {
  if (keep.has(id)) continue;
  AB.songs.delete(id);
  const s = Lib.songs.get(id);
  if (s && s.apple && s.transient) { Lib.songs.delete(id); if (Lib.byIdent.get(identKey(s.identity)) === id) Lib.byIdent.delete(identKey(s.identity)); }
 }
 if (!ids) AB.songs.clear();
}
/* Called when the account stops being connected (apple.js). Nothing is read again until the host confirms the account with
   a new appleBrowseState, which it sends after every authorization. */
export function onAppleDisconnected() {
 dropBrowse();
 AB.gen = null; AB.enabled = null;
 leaveDeadRoutes();
}
/* An Apple list in history belongs to one account generation. When that ends the route returns to Home and the history
   forgets it, so Back never opens a page of another account. */
export const listRouteValid = r => !!r && r.name === 'appleList' && appleConnected() && AB.gen !== null && r.gen === AB.gen && viewOn(r.view);
function leaveDeadRoutes() {
 const dead = x => x.route && x.route.name === 'appleList' && !listRouteValid(x.route);
 backStack.splice(0, backStack.length, ...backStack.filter(x => !dead(x)));
 fwdStack.splice(0, fwdStack.length, ...fwdStack.filter(x => !dead(x)));
 if (route.name === 'appleList' && !listRouteValid(route)) { setRoute({name: 'home'}); renderView({keepFocus: true}); }
}

const repaintFor = entry => {
 if (route.name === 'home' && HOME_FEEDS.includes(entry.key)) { if (entry.state !== 'loading') AB.announced.delete('home'); renderView({keepFocus: true}); }
 else if (route.name === 'appleList' && route.id === entry.key) { if (entry.state !== 'loading') AB.announced.delete(entry.key); renderView({keepFocus: true}); }
};
/* The focus target of item i on a list page: a track row has the key itself, and so does a song card that can't play; any
   other card is reached by its first control (the open button), whose key is the item key plus a suffix. */
function itemTarget(v, i) {
 return v.querySelector('[data-fk="i' + i + '"]') || v.querySelector('[data-fk^="i' + i + ':"]');
}
/* After Load more, the first new item takes focus. When nothing was added the button is gone, so focus goes to the last
   item, or to the page heading: never to the page body. */
function focusRow(entry) {
 const from = entry.focusFrom;
 entry.focusFrom = -1;
 if (route.name !== 'appleList' || route.id !== entry.key) return;
 const v = $('#view'); if (!v || typeof v.querySelector !== 'function') return;
 let el = from >= 0 ? itemTarget(v, from) : null;
 if (!el) {
  const a = document.activeElement;
  if (a && a !== document.body) return;
  el = entry.items.length ? itemTarget(v, entry.items.length - 1) : null;
 }
 if (el && typeof el.focus === 'function') el.focus({preventScroll: false}); else focusView();
}

/* ---------- Routes ---------- */
export function listRoute(view, detail, title, sub = null) {
 const ref = detail ? cleanRef(detail) : null;
 return {name: 'appleList', id: colKey(view, ref), view, ref, title, sub, gen: AB.gen};
}
export function openList(view, detail, title, sub) {
 if (!viewOn(view)) return;
 go(listRoute(view, detail, title, sub));
}
const tracksView = ref => ref.kind === 'album' ? 'albumTracks' : 'playlistTracks';

/* ---------- Actions ---------- */
const playableIds = entry => entry.items.filter(it => it.kind === 'song' && it.availability === 'playable').map(it => it.sid);
/* Play or queue the loaded songs of a collection. Only rows the host gave as playable go: an upload or unavailable row is
   never sent. A collection with a further page says so, so a partial queue is never presented as the whole playlist. */
export function playLoaded(entry, title, {queue = false, shuffle = false, at = 0} = {}) {
 const ids = playableIds(entry);
 if (!ids.length) { toast(BROWSE_LINES.nothingPlayable(title)); return false; }
 if (queue) { A.queueNext(ids); return true; }
 const start = Math.min(Math.max(0, at), ids.length - 1);
 // The queue path sends the picked song and at most QUEUE_CAP more, so the label names what is really sent.
 const sent = Math.min(shuffle ? ids.length : ids.length - start, QUEUE_CAP + 1);
 const cut = entry.cursor !== null || sent < ids.length;
 const label = !cut ? title : title + ' (' + (start === 0 && !shuffle ? 'first ' : '') + sent + (sent === 1 ? ' song)' : ' songs)');
 A.playList(ids, start, {kind: 'apple', id: entry.key, title: label}, shuffle, !!at);
 return true;
}
/* Play or queue an album or playlist from its card: its first page is read (or reused) and then queued through the existing
   Apple queue path. The answer must still belong to this account, or nothing plays. */
export function actCollection(ref, title, opts) {
 const view = tracksView(ref);
 if (!viewOn(view)) return;
 const existing = colOf(view, ref);
 if (existing && existing.state === 'done') { touch(existing); playLoaded(existing, title, opts); return; }
 const entry = existing || newEntry(view, ref);
 const gen = AB.gen;
 // Each different action waits its turn and runs in the order it was asked (Play, then Add to queue, does both); the same
 // action asked again while the list loads is the same request, so it runs once.
 const kind = (opts && opts.queue ? 'q' : 'p') + (opts && opts.shuffle ? 's' : '');
 if (entry.after.some(r => r.kind === kind)) { if (entry.reqId === null) request(entry, 'first'); return; }
 const run = e => { if (AB.gen === gen && appleConnected()) playLoaded(e, title, opts); };
 run.title = title; run.kind = kind;
 entry.after.push(run);
 if (entry.reqId === null) request(entry, 'first');
}

function itemMenu(btn, x) {
 const it = x.item;
 openMenu(btn, [{id: 'queue', label: BROWSE_LINES.addToQueue}], {align: 'right', onPick: () => {
  if (it.kind === 'song') { if (it.availability === 'playable') A.queueNext([it.sid]); }
  else actCollection(it.ref, it.title, {queue: true});
 }});
}
/* The row's place among the playable rows, by occurrence: a song listed twice starts from the row that was picked. */
function rowStart(x) {
 let n = 0;
 for (const r of x.entry.items) {
  if (r.kind !== 'song' || r.availability !== 'playable') continue;
  if (r === x.item) return n;
  n++;
 }
 return -1;
}

/* Clicks on Apple controls. True when the action was one of these. */
export function browseAct(act, el) {
 const x = regOf(el);
 switch (act) {
  case 'appleOpen': if (x && x.item && x.item.kind === 'card') openList(tracksView(x.item.ref), x.item.ref, x.item.title, x.item.subtitle); return true;
  case 'applePlay': {
   if (!x || !x.item) return true;
   const it = x.item;
   if (it.kind === 'song') { if (it.availability === 'playable') A.playSong(it.sid); }
   else if (it.kind === 'card') actCollection(it.ref, it.title, {});
   return true;
  }
  case 'appleMore': {
   if (!x || !x.item) return true;
   if (el.getAttribute('aria-expanded') === 'true') { closeMenu(); return true; }
   itemMenu(el, x); return true;
  }
  case 'applePlayRow': {
   if (!x || !x.item || x.item.availability !== 'playable') return true;
   const at = rowStart(x);
   if (at >= 0) playLoaded(x.entry, x.title, {at});
   return true;
  }
  case 'appleSeeAll': if (x && x.see) openList(x.see.view, x.see.ref, x.see.title); return true;
  case 'appleListPlay': case 'appleListShuffle': if (x && x.entry) playLoaded(x.entry, x.title, {shuffle: act === 'appleListShuffle'}); return true;
  case 'appleLoadMore': if (x && x.entry && request(x.entry, 'more')) renderView({keepFocus: true}); return true;
  case 'browseRetry': {
   const entries = x && x.entries ? x.entries : [];
   let any = false;
   for (const e of entries) if (retryCol(e)) any = true;
   if (any) { if (entries.some(e => e.state === 'loading')) announceLoading(route.name === 'home' ? 'home' : entries[0].key); renderView({keepFocus: true}); }
   return true;
  }
 }
 return false;
}
/* Enter or a double click on an Apple track row plays from that occurrence; an unavailable row does nothing. */
export function browseRowPlay(tr) {
 const x = regOf(tr);
 if (!x) return false;
 browseAct('applePlayRow', tr);
 return true;
}
