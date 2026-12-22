// Request scheduling, sidebar refreshes and recovery when the host retires a reference.

import {drawLibraryHearts} from '../actions.js';
import {AP, appleConnected} from '../apple.js';
import {live, send} from '../host.js';
import {SECTION_VIEWS, activeSection, cleanLibSection, sectionsFor, sidebarAppleRows} from '../logic/appleLibrary.js';
import {BROWSE_LINES} from '../logic/appleText.js';
import {WIRE, browsePayload, cleanRef, isCatalogId, refKey, sameRef} from '../logic/appleWire.js';
import {artKey} from '../ui/art.js';
import {setSidebarApple} from '../providers.js';
import {backStack, fwdStack, route, setRoute} from '../router.js';
import {toast} from '../ui/toast.js';
import {AB, HOME_FEEDS, SIDEBAR_VIEW, colKey, colOf, detailViewOf, homeOn, isSidebar, isStaleCode, likedLibraryOn, listPages, listRows, newEntry, purgeSongs, retire, sideItems, touch, viewOn} from './collections.js';
import {relinkSaved, savedRowsFor} from './savedPlaylists.js';
import {announceLoading, nearListEnd, repaintFor} from './pageUpdates.js';

/* ---------- The sidebar's Apple Music playlists ----------
   While an account is connected and the host advertises the libraryPlaylists read, the page reads the account's library
   playlists on its own, without Library being opened, and the sidebar lists each one as a row. The read is the same
   collection entry Library's Playlists section shows, so nothing is asked twice. Further pages are followed quietly (no
   focus move, no announcement) up to SIDEBAR_MAX_PAGES pages and MAX_LIST_ITEMS rows; a page that adds nothing ends it.
   The entry is kept out of the least recently used eviction so browsing other lists never drops the sidebar. A failed
   first or followed page is tried again quietly once a minute, at most SIDEBAR_RETRIES times in a row without the list
   growing; an expired sign in is never retried. A followed page that failed leaves a partial list, and the sidebar says so. */

export const SIDEBAR_MAX_PAGES = 8;
export const SIDEBAR_RETRY_MS = 60000;
export const SIDEBAR_RETRIES = 3;

const NO_QUIET_RETRY = ['expired', 'forbidden'];

/* Why the sidebar's list is missing or not whole: the code of its failed read, or of the next page it still had room for. */
function sideFailure(entry) {
 if (entry.state === 'failed') return entry.error;
 return entry.state === 'done' && entry.more === 'failed' && (entry.pages || 1) < SIDEBAR_MAX_PAGES ? entry.moreError : null;
}

export function clearSideRetry() { clearTimeout(AB.sideRetry); AB.sideRetry = 0; }
function ensureSidebarPlaylists() {
 if (!viewOn(SIDEBAR_VIEW)) return null;
 const had = colOf(SIDEBAR_VIEW);
 if (had) return had;
 const e = newEntry(SIDEBAR_VIEW, null);
 request(e, 'first');
 return e;
}
/* After a page of the playlists read: follow its verified cursor while the sidebar still has room. */
export function followSidebar(entry) {
 if (!isSidebar(entry) || entry.reqId !== null || entry.state !== 'done' || entry.more !== 'idle') return;
 // pages counts every page the entry holds (first, Load more, recovery or followed), so the bound is the list's, not ours.
 if (entry.cursor === null || (entry.pages || 1) >= SIDEBAR_MAX_PAGES || !appleConnected()) return;
 followLater(entry, entry.cursor, true);
}
function scheduleSideRetry(entry) {
 clearSideRetry();
 const code = sideFailure(entry);
 if (code === null || NO_QUIET_RETRY.includes(code) || AB.sideRetries >= SIDEBAR_RETRIES) return;
 const gen = AB.gen;
 AB.sideRetry = setTimeout(() => {
  AB.sideRetry = 0;
  if (AB.gen !== gen || !appleConnected() || colOf(SIDEBAR_VIEW) !== entry || sideFailure(entry) === null) return;
  AB.sideRetries++;
  retryCol(entry, {quiet: true});
  repaintFor(entry);
 }, SIDEBAR_RETRY_MS);
 if (AB.sideRetry && typeof AB.sideRetry.unref === 'function') AB.sideRetry.unref();
}
/* The Retry on the sidebar's Apple Music card: reads the list again now and resets the quiet retries. */
export function retrySidebarPlaylists() {
 const e = colOf(SIDEBAR_VIEW);
 if (!e) return !!ensureSidebarPlaylists();
 if (sideFailure(e) === null) return false;
 clearSideRetry();
 AB.sideRetries = 0;
 const ok = retryCol(e, {quiet: true});
 repaintFor(e);
 return ok;
}

/* Keeps the sidebar's Apple Music rows fed by the live account and the playlists read, and starts that read when it can.
   Rows from the last good read of this account generation stay while a Retry loads or fails, so the list never blanks. */
let sidebarKey = '';
/* force: a cover arrived. A cover that failed to load and was sent again keeps its path, and its failure was drawn by a
   page redraw, not here, so the key alone cannot tell; the sidebar draws only when its markup really changed. */
export function syncAppleSidebar(force = false) {
 const on = AP.status !== null, connected = appleConnected();
 const e = connected ? ensureSidebarPlaylists() : null;
 if (e && e.state === 'done') AB.sideLast = e.items.slice();
 const rows = e ? sidebarAppleRows(sideItems(e), AB.played) : [];
 if (connected) relinkSaved();
 let saved = connected ? savedRowsFor(e) : [];
 const failure = e ? sideFailure(e) : null;
 const snap = {
  on, connected, enabled: connected && AB.gen !== null ? AB.enabled : null,
  state: failure !== null ? 'failed' : e ? e.state : 'idle', error: failure, partial: failure !== null && e.state === 'done', retrying: !!AB.sideRetry,
  count: null, rows, saved
 };
 const key = JSON.stringify({...snap, rows: rows.map(r => [r.id, r.title, r.trackCount, artKey(r.art), r.played]), saved: saved.map(r => [r.id, r.title, r.trackCount, artKey(r.art), r.ref ? refKey(r.ref) : '', r.genre || ''])});
 if (key === sidebarKey && !force) return;
 sidebarKey = key;
 setSidebarApple(snap);
 if (typeof AB.onSidebar === 'function') AB.onSidebar();
}

/* The quiet retries are counted again once the list is whole or longer than it has been since it last was. Loading the same
   first pages again is no progress, so a next page that always fails cannot keep them going for good. */
export function countSideProgress(entry) {
 if (entry.reqId === null && !entry.follow && sideFailure(entry) === null) { AB.sideRetries = 0; AB.sideBest = 0; return; }
 if (entry.items.length > AB.sideBest) { AB.sideRetries = 0; AB.sideBest = entry.items.length; }
}
/* The host turned the playlists read off within the same account generation: its list, play order and quiet retry go, and
   turning it on again reads from the start. A page waiting for this list settles instead of loading for good. */
export function dropSidebar() {
 const e = colOf(SIDEBAR_VIEW);
 clearSideRetry(); AB.sideRetries = 0; AB.sideBest = 0; AB.sideLast = []; AB.played.clear();
 if (!e) return;
 retire(e); AB.cols.delete(e.key); AB.countDirty.delete(e);
 const after = e.after; e.after = [];
 for (const fn of after) if (typeof fn.fail === 'function') fn.fail('unavailable');
}

/* The page's own wait for one answer. It must outlast what the host may spend on it: a read waiting its turn behind two
   others, Apple's 10 s request limit and one retry of a timed out read. A shorter wait (it was 15 s) gave up while the
   host's retry was still on its way, so a slow Library read showed "Couldn't load" although it would have arrived. */
export const BROWSE_TIMEOUT_MS = 35000;

export const RECOVERY_MAX_PAGES = 8;
/* The host refuses a next page asked for within 250 ms of the last one (its Load more cooldown), so a page that nobody
   clicked for waits a little longer than that. */
export const BROWSE_FOLLOW_MS = 350;

/* Library sections and Liked quietly follow cursors until this many items are loaded; the user gets Load more beyond it. */
export const LIBRARY_FIRST_TARGET = 100;
export const LIBRARY_FOLLOW_MAX_PAGES = 8;
const AUTO_FOLLOW_VIEWS = new Set(['librarySongs', 'libraryAlbums', 'libraryArtists', 'libraryPlaylists', 'favorites']);
/* Home reads Apple's recommendation groups two at a time. It quietly follows the host's verified cursor until this many groups
   are loaded or this many pages were read, so Home can show more than Top picks and one or two groups. */
export const HOME_GROUP_TARGET = 10;
export const HOME_FOLLOW_MAX_PAGES = 5;

// One retained search page lets typing rerank immediately. Retire only the old
// request, keeping its displayed songs alive until the replacement is adopted.
export function requestCatalog(query, retry = false) {
 if (!viewOn('search') || !browsePayload('search', null, null, false, query)) return;
 const entry = colOf('search') || newEntry('search', null);
 if (entry.query === query && !retry) return;
 retire(entry);
 touch(entry);
 entry.query = query;
 request(entry);
 repaintFor(entry);
}

/* Sends one page request for an entry. mode is first, more or refresh. A request already on its way is never sent twice.
   More uses the display cursor by default; recovery passes its raw host cursor explicitly so a cleared Load more cursor
   never stops the scan. */
export function request(entry, mode = 'first', cursor = null, {quiet = false} = {}) {
 if (!entry || !viewOn(entry.view) || entry.reqId !== null) return false;
 const next = mode === 'more' ? (cursor !== null ? cursor : entry.cursor) : null;
 // A next page that is waiting for the host's cooldown is already on its way, unless the user clicks Load more now:
 // a click replaces the quiet follow instead of being refused for a few hundred milliseconds.
 if (mode === 'more' && entry.follow) {
  if (quiet || entry.more === 'loading') return false;
  clearTimeout(entry.follow); entry.follow = 0;
 }
 if (mode === 'more' && (entry.state !== 'done' || next === null)) return false;
 const payload = browsePayload(entry.view, entry.detail, next, mode === 'refresh', entry.query);
 if (!payload) return false;
 // Reading the list again from its first page leaves no failed next page behind, or a later Retry would ask for that one.
 if (mode !== 'more') { entry.more = 'idle'; entry.moreError = null; clearTimeout(entry.follow); entry.follow = 0; }
 const id = send(WIRE.in.browse, payload);
 if (!Number.isSafeInteger(id)) {
  if (mode === 'more') { entry.more = 'failed'; entry.moreError = 'unavailable'; } else { entry.state = 'failed'; entry.error = 'unavailable'; }
  if (isSidebar(entry)) { scheduleSideRetry(entry); syncAppleSidebar(); }
  return false;
 }
 const gen = AB.gen;
 entry.reqId = id;
 if (mode !== 'more') entry.askedAt = Date.now();
 if (mode === 'more') { entry.more = 'loading'; entry.moreError = null; } else { entry.state = 'loading'; entry.error = null; }
 AB.pending.set(id, {entry, gen, mode, quiet});
 entry.timer = setTimeout(() => { if (AB.pending.has(id) && AB.pending.get(id).entry === entry) fail(entry, mode, 'timeout'); }, BROWSE_TIMEOUT_MS);
 return true;
}
/* Asks for the next page without a click, once the host's cooldown after the last page is over. The entry shows as loading
   more while it waits. A refresh or the end of the entry (retire) cancels it. */
function followLater(entry, cursor, quiet, showLoading = true) {
 if (entry.reqId !== null || entry.follow) return;
 // A quiet initial follow for a Library first load leaves Load more usable while it waits; sidebar and recovery
 // follows keep showing their loading state as before.
 if (showLoading) { entry.more = 'loading'; entry.moreError = null; }
 entry.follow = setTimeout(() => {
  entry.follow = 0;
  if (AB.cols.get(entry.key) !== entry || entry.reqId !== null) return;
  if (!request(entry, 'more', cursor, {quiet})) fail(entry, 'more', 'unavailable');
 }, BROWSE_FOLLOW_MS);
 if (showLoading) repaintFor(entry);
}
/* ---------- Recovery from an evicted host reference ----------
   The worker keeps a bounded number of collections and pages, and drops older references when it makes room. A detail
   read that meets a dead reference recovers once: the page refreshes the feed that owned the card with refresh:true,
   follows its fresh cursor within a bounded number of pages, matches the card again by its typed reference and stable
   supplied fields, and sends the detail read once more. Two indistinguishable cards stop with an honest ambiguity line,
   and a second refusal settles honestly. Playback commands are never retried here: host command errors are not correlated,
   so replaying a batch could repeat accepted commands or restart playback after an unrelated refusal. */

/* A genre chip opens a chart page (view charts). It is not an album, playlist or artist page, so cards elsewhere never open it. */
const recoveryViewOf = ref => ref && ref.kind === 'genre' ? 'charts' : detailViewOf(ref);
const cardStableKey = it => it && it.kind === 'card'
 ? 'card|' + it.ref.namespace + '|' + it.ref.kind + '|' + it.title + '|' + (it.subtitle || '') + '|' + (it.trackCount == null ? '' : it.trackCount)
 : '';
/* A catalog playlist card with a stable catalog id names the same playlist when its title and subtitle also match, even
   after a refresh gives it a new opaque handle. Other cards have no identity here beyond their reference: metadata alone
   is never proof. */
const sameCatalogPlaylist = (original, candidate) => !!(original && candidate
 && original.kind === 'card' && candidate.kind === 'card'
 && original.ref && candidate.ref
 && original.ref.namespace === 'catalog' && original.ref.kind === 'playlist'
 && candidate.ref.namespace === 'catalog' && candidate.ref.kind === 'playlist'
 && isCatalogId(original.catalogId)
 && candidate.catalogId === original.catalogId
 && candidate.title === original.title
 && (candidate.subtitle || '') === (original.subtitle || ''));
/* Apple's own id on both cards says it is the same album, whatever handle a refresh gave it. */
const sameCatalogAlbum = (a, b) => !!(a && b && a.ref?.namespace === 'catalog' && a.ref.kind === 'album' && b.ref?.namespace === 'catalog' && b.ref.kind === 'album'
 && isCatalogId(a.catalogId) && a.catalogId === b.catalogId);
/* Visits cards in a feed directly or inside nested recommendation shelves, and rows/tabs in list pages. */
function eachFreshItem(entry, fn) {
 for (const it of entry.items) {
  if (it.kind === 'shelf') { for (const x of it.items) if (x.kind === 'card' && fn(x)) return true; }
  else if (fn(it)) return true;
 }
 return false;
}
/* Exact typed references win even when cards reorder. A catalog playlist card with the same stable catalog id and
   matching title/subtitle is the same playlist even when its opaque handle changed, so it is an exact identity match
   too. Metadata-only candidates are never used to open or play an item: the wire cannot attest that a cursorless page
   is complete rather than trimmed, so without a stable catalog id the scan stays exact-reference-only. Two
   indistinguishable candidates still report ambiguity instead of picking by position. */
function matchFreshCard(entry, original) {
 const wantRef = cleanRef(original && original.ref), wantKey = cardStableKey(original);
 let exactRefCard = null, catalogCard = null; const candidates = [];
 eachFreshItem(entry, it => {
  if (!it || it.kind !== 'card') return false;
  if (wantRef && sameRef(cleanRef(it.ref), wantRef)) { exactRefCard = it; return true; }
  if (!catalogCard && (sameCatalogPlaylist(original, it) || sameCatalogAlbum(original, it))) catalogCard = it;
  if (wantKey && cardStableKey(it) === wantKey) candidates.push(it);
  return false;
 });
 const exact = exactRefCard || catalogCard;
 if (exact) return {exact, fallback: null, ambiguous: false};
 // Apple names its genres and each name appears once in the genre feed, so the one genre card with the same name is the same
 // genre even when its handle changed. (Playlists and albums keep the stricter rule: a lookalike is never trusted.)
 if (wantRef && wantRef.kind === 'genre' && candidates.length === 1) return {exact: candidates[0], fallback: null, ambiguous: false};
 return {exact: null, fallback: candidates.length === 1 ? candidates[0] : null, ambiguous: candidates.length > 1};
}
function matchFreshShelf(entry, origin) {
 const wantRef = cleanRef(origin && origin.ref);
 let exact = null; const candidates = [];
 for (const it of entry.items) {
  if (!it || it.kind !== 'shelf') continue;
  if (wantRef && sameRef(cleanRef(it.ref), wantRef)) { exact = it; break; }
  if (it.title === origin.shelfTitle) candidates.push(it);
 }
 return {exact, fallback: candidates.length === 1 ? candidates[0] : null, ambiguous: candidates.length > 1};
}
function remapDetail(entry, freshRef, title, sub, genre) {
 const oldKey = entry.key, newKey = colKey(entry.view, freshRef);
 const origin = AB.origins.get(oldKey) || entry.origin || null;
 entry.detail = freshRef;
 if (title) entry.title = title;
 if (sub !== undefined) entry.sub = sub;
 if (genre !== undefined) entry.genre = genre;
 if (origin) entry.origin = origin;
 if (newKey !== oldKey) {
  if (AB.cols.get(oldKey) === entry) AB.cols.delete(oldKey);
  entry.key = newKey; AB.cols.set(newKey, entry);
  if (origin) { AB.origins.delete(oldKey); AB.origins.set(newKey, origin); }
 }
 const fix = r => r && r.name === 'appleList' && r.id === oldKey ? {...r, id: newKey, ref: freshRef, title: entry.title || r.title, sub: entry.sub !== null && entry.sub !== undefined ? entry.sub : r.sub, ...(entry.genre || r.genre ? {genre: entry.genre || r.genre} : {})} : r;
 const cur = fix(route);
 if (cur !== route && (cur.id !== route.id || cur.ref !== route.ref || cur.title !== route.title || cur.sub !== route.sub || cur.genre !== route.genre)) setRoute(cur);
 for (const list of [backStack, fwdStack]) for (let i = 0; i < list.length; i++) {
  const item = list[i];
  if (item && item.route) { const n = fix(item.route); if (n !== item.route) list[i] = {...item, route: n}; }
 }
}
/* The entry for a card's owning feed: the live one when it is still loaded, else a fresh entry that will read the feed
   again. A parent that is itself a detail keeps its own origin chain through AB.origins. */
function ownerEntry(origin, child) {
 if (!origin || !origin.key || origin.key === child.key) return null;
 let parent = AB.cols.get(origin.key) || null;
 if (parent && parent === child) return null;
 if (!parent) parent = newEntry(origin.view, origin.detail || null);
 return parent;
}
/* A refresh of the owning feed has arrived: look for the exact typed reference, or for a catalog playlist card with the
   same stable catalog id and matching metadata when its handle rotated. When it is not on the loaded pages yet, keep
   following the raw host cursor up to RECOVERY_MAX_PAGES. The display cursor is never used to decide whether the scan
   ended: a duplicate-only page, the row cap or host frame trimming can clear it without the host attesting exhaustion.
   Metadata-only matches are refused, and exhaustion, the page bound or a second refusal settles honestly because
   staleTries is already one. */
function makeRecoveryHandler(entry, origin, retryMode) {
 const handler = freshParent => {
  if (!appleConnected() || AB.gen === null || AB.cols.get(entry.key) !== entry) return;
  handler.pages += 1;
  const match = origin.kind === 'shelf' ? matchFreshShelf(freshParent, origin) : matchFreshCard(freshParent, origin.item);
  if (!match.exact) {
   const parentLive = freshParent.state === 'done' && AB.cols.get(freshParent.key) === freshParent;
   const atBound = handler.pages >= RECOVERY_MAX_PAGES;
   const rawNext = freshParent.rawCursor;
   const canFollow = parentLive && rawNext !== null && !atBound;
   if (canFollow) {
    freshParent.after.push(handler);
    followLater(freshParent, rawNext, false);
    return;
   }
   // A metadata-only candidate is never proof of the same item: refuse it at exhaustion, at the bound or after trimming.
   fail(entry, retryMode, (match.fallback || match.ambiguous) ? 'ambiguous' : 'notFound');
   return;
  }
  const freshItem = match.exact;
  let freshRef = null, title = entry.title, sub = entry.sub;
  if (origin.kind === 'shelf') {
   freshRef = cleanRef(freshItem.ref);
   if (freshItem.title) title = freshItem.title;
  } else {
   freshRef = cleanRef(freshItem.ref);
   title = freshItem.title;
   if (freshRef && freshRef.kind !== 'genre') sub = freshItem.subtitle;
  }
  const fits = freshRef && (origin.kind === 'shelf' ? freshRef.kind === 'shelf' : recoveryViewOf(freshRef) === entry.view);
  if (!fits) { fail(entry, retryMode, 'notFound'); return; }
  const genre = origin.kind === 'shelf' ? undefined : freshItem.genre;
  remapDetail(entry, freshRef, title, sub, genre);
  if (!request(entry, retryMode)) { fail(entry, retryMode, 'unavailable'); return; }
  repaintFor(entry);
 };
 handler.pages = 0;
 handler.fail = code => { fail(entry, retryMode, code === 'ambiguous' ? 'ambiguous' : isStaleCode(code) ? 'notFound' : code); };
 handler.title = entry.title || BROWSE_LINES.itemGone;
 return handler;
}
/* Starts the one recovery for an entry. mode is the request mode the caller wants after the owning feed is refreshed
   ('first' for a detail that never loaded, 'refresh' if a detail page itself must be reloaded). */
function recoverStale(entry, mode) {
 if (!entry || !appleConnected() || AB.gen === null || entry.staleTries >= 1) return false;
 const origin = entry.detail ? (entry.origin || AB.origins.get(entry.key) || null) : null;
 if (origin && entry.detail) {
  const parent = ownerEntry(origin, entry);
  let pendingParent = parent && parent.reqId !== null ? AB.pending.get(parent.reqId) : null;
  // A page the sidebar is following on its own gives way: recovery refreshes the feed, and its late answer is ignored.
  if (pendingParent && pendingParent.mode === 'more' && pendingParent.quiet && !parent.after.length) { retire(parent); parent.more = 'idle'; pendingParent = null; }
  if (parent && parent.view && viewOn(parent.view) && !(pendingParent && pendingParent.mode === 'more')) {
   entry.staleTries = 1;
   touch(parent);
   const handler = makeRecoveryHandler(entry, origin, mode);
   parent.after.push(handler);
   if (parent.reqId !== null) return true;
   if (request(parent, 'refresh')) { repaintFor(parent); return true; }
   parent.after.pop();
  }
 }
 // A top-level feed or a detail without its owning card is refreshed itself once with refresh:true.
 entry.staleTries = 1;
 if (request(entry, 'refresh')) { repaintFor(entry); return true; }
 entry.staleTries = 0;
 return false;
}
export function fail(entry, mode, code) {
 retire(entry);
 if (entry.view === 'search') {
  entry.state = 'failed';
  entry.error = code;
  repaintFor(entry);
  return;
 }
 if (mode !== 'more' && isStaleCode(code) && recoverStale(entry, mode)) return;
 if (mode === 'more') {
  entry.more = 'failed'; entry.moreError = code;
  const waiting = entry.after.filter(fn => typeof fn.fail === 'function');
  if (waiting.length) { entry.after = entry.after.filter(fn => typeof fn.fail !== 'function'); for (const fn of waiting) fn.fail(code); }
  if (isSidebar(entry)) { scheduleSideRetry(entry); syncAppleSidebar(); }
  repaintFor(entry);
  return;
 }
 const after = entry.after; entry.after = [];
 const oldSongs = entry.songs;
 entry.songs = new Set(); entry.items = []; entry.cursor = null; entry.rawCursor = null;
 entry.state = 'failed';
 entry.error = code === 'ambiguous' ? 'ambiguous' : entry.detail ? (isStaleCode(code) ? 'notFound' : code) : (isStaleCode(code) ? 'unavailable' : code);
 entry.staleTries = 0;
 if (entry.view === 'favorites') { AB.favorites = null; drawLibraryHearts(); }
 purgeSongs(oldSongs);
 for (const fn of after) if (typeof fn.fail === 'function') fn.fail(code);
 const actions = after.filter(fn => typeof fn.fail !== 'function');
 if (isSidebar(entry)) { scheduleSideRetry(entry); syncAppleSidebar(); }
 repaintFor(entry);
 // A Play, Add to queue or detail read waiting for this list says once why it could not finish.
 if (actions.length) toast(code === 'ambiguous' ? BROWSE_LINES.itemAmbiguous : isStaleCode(code) && entry.detail ? BROWSE_LINES.itemGone : BROWSE_LINES.listFailed(actions[0].title || 'this collection'));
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
/* Library at Apple Music: only the chosen section is read, once per account generation; a finished or failed page is
   asked again by its own Retry, never by a redraw. */
export function ensureLibrary(source, section) {
 if (source !== 'apple' || !live || !appleConnected() || AB.gen === null || AB.enabled === null) return;
 const secs = sectionsFor(AB.enabled);
 if (!secs.length) return;
 const sec = activeSection(cleanLibSection(section), secs);
 const view = SECTION_VIEWS[sec];
 if (!viewOn(view)) return;
 const had = colOf(view);
 const e = ensureCol(view);
 if (!had && e && e.state === 'loading') announceLoading('lib:' + view);
}
/* Liked songs: the Apple Music Favorites feed is read only when the host advertises the view; on a PC-only filter the
   page stays purely local until the listener picks All or Apple Music. */
export function ensureLiked(filter = 'all') {
 if (filter === 'pc' || !live || !appleConnected() || AB.gen === null || AB.enabled === null) return;
 if (AB.enabled.favorites !== true) return;
 const had = colOf('favorites');
 const e = ensureCol('favorites');
 if (!had && e && e.state === 'loading') announceLoading('liked');
}
/* Coming to the favorites on Liked songs reads them again, unless they were asked for less than a minute ago. */
export const FAVORITES_FRESH_MS = 60000;
export function refreshLiked() {
 const e = colOf('favorites');
 if (e && e.reqId === null && e.state !== 'idle' && Date.now() - (e.askedAt || 0) >= FAVORITES_FRESH_MS) request(e, 'refresh');
}
/* Library first loads quietly follow cursors until enough rows are loaded for the initial view, the favorites until they are all
   there. The library songs go on when the listener comes near the end of what is loaded. The host cooldown is respected through followLater; the page bound mirrors the sidebar follow. */
export function autoFollow(entry) {
 const home = entry.view === 'recommendations', songs = entry.view === 'librarySongs', all = entry.view === 'favorites';
 if (!(home || AUTO_FOLLOW_VIEWS.has(entry.view)) || entry.detail || isSidebar(entry)) return;
 if (!appleConnected() || entry.reqId !== null || entry.follow || entry.state !== 'done' || entry.more !== 'idle') return;
 if (entry.cursor === null || (entry.pages || 1) >= (home ? HOME_FOLLOW_MAX_PAGES : all || songs ? listPages(entry.view) : LIBRARY_FOLLOW_MAX_PAGES)) return;
 const target = home ? HOME_GROUP_TARGET : all ? listRows(entry.view) : Math.max(LIBRARY_FIRST_TARGET, entry.redrawAt || 0);
 if (entry.items.length >= target && !(songs && nearListEnd(entry))) return;
 followLater(entry, entry.cursor, true, false);
}
/* The page was scrolled. */
export function followScroll() {
 const songs = colOf('librarySongs');
 if (songs) autoFollow(songs);
}
/* quiet: asked by the sidebar, so a page it brings moves no focus and says nothing. */
export function retryCol(entry, {quiet = false} = {}) {
 if (!entry || entry.reqId !== null) return false;
 const ok = retryRequest(entry, quiet);
 if (ok && isSidebar(entry)) { clearSideRetry(); syncAppleSidebar(); }
 return ok;
}
function retryRequest(entry, quiet) {
 if (entry.more === 'failed') {
  // A cursor the host no longer holds cannot be retried: the whole list is read again from its first page.
  if (entry.moreError === 'invalidRequest' || entry.moreError === 'stale' || entry.moreError === 'notFound') { entry.items = []; entry.cursor = null; entry.rawCursor = null; entry.more = 'idle'; return request(entry, 'refresh'); }
  // A page recovery asked for by the raw cursor is asked for by it again when the display cursor is gone.
  return request(entry, 'more', entry.cursor !== null ? entry.cursor : entry.rawCursor, {quiet});
 }
 AB.announced.delete(entry.key);
 return request(entry, 'first');
}
