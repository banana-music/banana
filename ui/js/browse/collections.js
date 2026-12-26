// Account state, cached collections, card references and list routes.

import {AP, appleConnected} from '../apple.js';
import {AA} from '../appleArtist.js';
import {hasOp, live} from '../host.js';
import {showsLikedLibrary} from '../logic/appleLibrary.js';
import {WIRE, cleanGenre, cleanRef, refKey} from '../logic/appleWire.js';
import {identKey} from '../logic/clean.js';
import {listOf} from '../logic/rowWindow.js';
import {backStack, fwdStack, go, route} from '../router.js';
import {RECENT_SONGS} from '../logic/recentSongs.js';
import {Lib, S, store} from '../state.js';
import {$$} from '../ui/dom.js';

/* ---------- Apple Music Home and list pages: the page side of appleBrowse ----------
   AB.gen is the account generation of the last appleBrowseState, AB.enabled its collection flags. Every collection the page
   reads (a Home feed, a full shelf, an album or playlist) has one entry in AB.cols, keyed by view and detail reference. An entry
   holds its own state, the loaded items in source order and the next cursor the host verified. AB.pending maps the message id
   of each request still waiting to its entry and the generation it was sent in; an id is in there only until its answer, a
   failure or the timeout, so a late answer has nothing to change. Everything here lives in memory only: a sign-out, a new
   account or a new storefront clears it at once, and nothing is written to the page's saved state.
   AB.favorites holds the catalog ids of the favorites as they were last read, or null while they are not known. */

/* Bounded like the host: at most eight collections, and a collection keeps at most eight pages of 25 rows in the worker.
   Page nine retires the oldest page and its play/open bindings, so the UI list cap is derived from those retained rows
   (8 x 25 = 200) and never shows rows that can no longer open. */
export const COL_LIMIT = 8;
export const LIST_MAX_PAGES = 8;
export const LIST_PAGE_ROWS = 25;
export const MAX_LIST_ITEMS = LIST_MAX_PAGES * LIST_PAGE_ROWS;
/* The listener's Apple Music favorites and library songs are shown in full, so these two lists may be longer. The host keeps as many
   pages of them. */
export const LONG_LIST_MAX_PAGES = 80;
export const listPages = view => view === 'favorites' || view === 'librarySongs' ? LONG_LIST_MAX_PAGES : LIST_MAX_PAGES;
export const listRows = view => listPages(view) * LIST_PAGE_ROWS;

export const HOME_FEEDS = ['recommendations', 'recent', 'charts'];

/* origins remembers which feed card opened a detail (keyed by the detail entry's key) so a dead host reference can
   refresh that feed once and open the card again with the fresh handle. Entries without a retained route drop their
   origin as soon as they leave the collection set. */
export const AB = {gen: null, seen: null, enabled: null, cols: new Map(), favorites: null, pending: new Map(), songs: new Set(), reg: new Map(), regN: 0, announced: new Set(), onSidebar: null, origins: new Map(), countTimer: 0, countDirty: new Set(), played: new Map(), playedAt: 0, sideLast: [], sideRetry: 0, sideRetries: 0, sideBest: 0, cardArt: new Map(), cardToken: new Map()};
const CARD_ART_LIMIT = 256;

/* Failure codes that mean a host reference or cursor is no longer held: the host evicted its collection or the account
   changed underneath a page. A detail read recovers from these once. Host command errors carry no correlation id, so
   playback commands are never replayed here. */
const STALE_CODES = ['notFound', 'stale', 'invalidRequest'];
export const isStaleCode = code => STALE_CODES.includes(code);

export const colKey = (view, detail) => view + (detail ? ':' + refKey(detail) : '');
export const colOf = (view, detail = null) => AB.cols.get(colKey(view, detail)) || null;
/* True when the host advertises the browse read at all; a host without it shows an honest unavailable line, not a spinner. */
export const browseSupported = () => live && hasOp(WIRE.in.browse);
export const browseOn = () => live && appleConnected() && AB.gen !== null && AB.enabled !== null && hasOp(WIRE.in.browse);
export const viewOn = view => browseOn() && AB.enabled[view] === true;
/* Home shows its Apple section only when one of its feeds can be read for the confirmed account. */
export const homeOn = () => HOME_FEEDS.some(viewOn);

/* Liked songs shows the Apple Music library instead of the favorites. */
export const likedLibraryOn = (r = route) => showsLikedLibrary(r) && viewOn('librarySongs');

export const SIDEBAR_VIEW = 'libraryPlaylists';

export const isSidebar = entry => entry.view === SIDEBAR_VIEW && !entry.detail;

/* The cards behind the rows on screen: the loaded ones, else the last good read of this account generation. */
export const sideItems = entry => entry.state === 'done' ? entry.items : AB.sideLast;

/* ---------- Action registry: drawn controls name a short token; a click looks the item up at that moment ---------- */
function rememberCard(map, ref, value) {
 if (!ref || typeof value !== 'string' || !value) return;
 const k = refKey(ref);
 if (map.has(k)) map.delete(k);
 else if (map.size >= CARD_ART_LIMIT) map.delete(map.keys().next().value);
 map.set(k, value);
}
export function clearReg() { AB.reg.clear(); AB.regN = 0; }
function rememberCover(card) { rememberCard(AB.cardArt, card.ref, card.art); rememberCard(AB.cardToken, card.ref, card.artToken); }
export function reg(x) {
 if (x && x.item && x.item.kind === 'card') rememberCover(x.item);
 const t = 'a' + (++AB.regN); AB.reg.set(t, x); return t;
}
export const regOf = el => { const t = el && el.dataset ? el.dataset.ai : undefined; return t ? AB.reg.get(t) || null : null; };

/* ---------- Requests ---------- */
export function retire(entry) {
 if (!entry) return;
 clearTimeout(entry.timer); entry.timer = 0;
 clearTimeout(entry.follow); entry.follow = 0;
 if (entry.reqId !== null && AB.pending.has(entry.reqId) && AB.pending.get(entry.reqId).entry === entry) AB.pending.delete(entry.reqId);
 entry.reqId = null;
}
/* Origins are kept only while a live detail entry or a retained history route still names that detail key. A detail
   opened through Play has no route, so its origin goes when its entry leaves the collection set. */
export function pruneOrigins() {
 const keep = new Set();
 const addRoute = r => { if (r && r.name === 'appleList' && typeof r.id === 'string') keep.add(r.id); };
 addRoute(route);
 for (const item of backStack) if (item && item.route) addRoute(item.route);
 for (const item of fwdStack) if (item && item.route) addRoute(item.route);
 for (const e of AB.cols.values()) if (e.detail) keep.add(e.key);
 for (const key of [...AB.origins.keys()]) if (!keep.has(key)) AB.origins.delete(key);
}
export function newEntry(view, detail) {
 const key = colKey(view, detail);
 const entry = {key, view, detail, title: null, sub: null, origin: detail ? (AB.origins.get(key) || null) : null, staleTries: 0, state: 'idle', error: null, items: [], cursor: null, rawCursor: null, total: null, collection: null, more: 'idle', moreError: null, focusFrom: -1, reqId: null, timer: 0, follow: 0, after: [], songs: new Set()};
 AB.cols.delete(key);
 AB.cols.set(key, entry);
 // Least recently used first: Home feeds are touched on every Home draw, so they stay. The rows of a list that goes are
 // dropped with it, unless something still shows or plays them, so the page songs stay bounded with the lists.
 // The library playlists read feeds the sidebar, which is always on screen, so it is never the one that goes.
 while (AB.cols.size > COL_LIMIT) {
  const oldest = [...AB.cols.keys()].find(k => k !== SIDEBAR_VIEW && k !== key);
  if (oldest === undefined) break;
  const gone = AB.cols.get(oldest);
  retire(gone); AB.cols.delete(oldest);
  purgeSongs(gone.songs);
 }
 pruneOrigins();
 return entry;
}

export function touch(entry) { AB.cols.delete(entry.key); AB.cols.set(entry.key, entry); }

export const detailViewOf = ref => !ref ? null : ref.kind === 'album' ? 'albumTracks' : ref.kind === 'playlist' ? 'playlistTracks' : ref.kind === 'artist' ? 'artistAlbums' : null;

/* Browse rows become page songs so the existing queue path can play them. They go with the account, or with the list that
   was evicted, unless the queue, a search, an artist page or another loaded list still shows the same recording. */
/* Songs of an older answer whose rows are still on screen: they go when those rows do (views/resultHold.js). A long table that is
   read again draws its rows from them as the listener scrolls. */
let stillShown = new Set();
export function purgeLeftSongs() {
 const ids = stillShown;
 stillShown = new Set();
 if (ids.size) purgeSongs(ids);
}
export function purgeSongs(ids = null) {
 const keep = new Set();
 // An account that ended takes every song along, on screen or not.
 if (ids) for (const row of [...$$('#view .find [data-song]'), ...$$('#view .atable[data-long]').flatMap(table => listOf(table)?.rows || [])]) if (AB.songs.has(row.dataset.song)) keep.add(row.dataset.song);
 for (const id of ids || []) if (keep.has(id)) stillShown.add(id);
 if (S.cur) keep.add(S.cur.song);
 for (const e of S.up) keep.add(e.song);
 // Recently played from every source holds Apple songs too (logic/recentSongs.js). They stay through a list leaving and
 // through a passing Apple state such as starting or recovering; apple.js takes them out of it first when the account ends.
 if (RECENT_SONGS.on) for (const id of store.recent) keep.add(id);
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

/* ---------- Routes ---------- */
export function listRoute(view, detail, title, sub = null, genre = null) {
 const ref = detail ? cleanRef(detail) : null;
 const clean = cleanGenre(genre);
 const r = {name: 'appleList', id: colKey(view, ref), view, ref, title, sub, gen: AB.gen};
 if (clean) r.genre = clean;
 return r;
}
export function openList(view, detail, title, sub = null, origin = null, genre = null) {
 if (!viewOn(view)) return;
 const ref = detail ? cleanRef(detail) : null;
 if (detail && !ref) return;
 if (ref) {
  const key = colKey(view, ref);
  if (origin) AB.origins.set(key, origin);
  // A sidebar row is no registered card, and its list can be read again while the page opens: the page keeps the row's cover.
  if (origin && origin.item && origin.item.kind === 'card') rememberCover(origin.item);
  // A reference that already failed honestly after its one recovery gets a fresh user-initiated attempt on reopen.
  const old = AB.cols.get(key);
  if (old && old.state === 'failed' && (old.error === 'notFound' || old.error === 'ambiguous')) { retire(old); AB.cols.delete(key); }
 }
 go(listRoute(view, ref, title, sub, genre));
 pruneOrigins();
}

export const cardOrigin = (entry, item) => entry && item
 ? {key: entry.key, view: entry.view, detail: entry.detail || null, kind: 'card', item} : null;
