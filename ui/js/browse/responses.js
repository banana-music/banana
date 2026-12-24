// Host replies, cover metadata and account changes.

import {appleConnected, appleTrackId} from '../apple.js';
import {forgetArtistLinks, noteArtistName} from '../appleArtist.js';
import {dropHiRes} from '../appleHiRes.js';
import {cleanBrowseFailed, cleanBrowseMeta, cleanBrowsePage, cleanBrowseState, refKey, sameRef} from '../logic/appleWire.js';
import {identKey} from '../logic/clean.js';
import {backStack, fwdStack, route, setRoute} from '../router.js';
import {drawMoreSongs, renderView} from '../views/index.js';
import {AB, SIDEBAR_VIEW, clearReg, colOf, isSidebar, listPages, listRows, pruneOrigins, purgeSongs, retire, viewOn} from './collections.js';
import {clearSavedSession, relinkSaved, savedRecords, savedRefs} from './savedPlaylists.js';
import {announce, favoritesChanged, focusRow, pageRegion, repaintFor} from './pageUpdates.js';
import {autoFollow, clearSideRetry, countSideProgress, dropSidebar, fail, followSidebar, syncAppleSidebar} from './requests.js';

const ORDERED = ['playlistTracks', 'albumTracks', 'librarySongs', 'favorites'];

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

export function onApplePlaylistGenreKey(p) {
 const pend = p && pendingOf(p.id);
 if (!pend || !appleConnected() || pend.gen !== AB.gen || p.generation !== AB.gen) return;
 const {entry} = pend;
 if (entry.view !== 'playlistTracks' || entry.detail?.kind !== 'playlist' || entry.detail.namespace !== 'library') return;
 if (typeof p.key === 'string' && /^[a-f0-9]{64}$/.test(p.key)) pend.genreKey = p.key;
}

/* The favorites and the library songs can be many pages. Reading a list again keeps the rows on screen until as many are back, so it
   does not shrink under the listener; a library nobody looks at starts over with its first rows. The favorites arrive without a
   click, so past the first hundred only every eighth page of them is drawn. */
function holdRedraw(entry, mode, quiet, before) {
 const all = entry.view === 'favorites';
 if (!(all || entry.view === 'librarySongs') || entry.cursor === null || (mode === 'more' && !quiet)) { entry.redrawAt = 0; return false; }
 if (mode === 'refresh') entry.redrawAt = all || pageRegion(entry) !== null ? before : 0;
 if (entry.items.length < (entry.redrawAt || 0)) return true;
 entry.redrawAt = 0;
 return all && entry.items.length > 100 && entry.pages % 8 !== 0;
}
/* Until all of them are read again, the ones known before still count. */
function noteFavorites(entry) {
 const ids = entry.items.map(it => it.track?.identity.catalog).filter(Boolean);
 AB.favorites = new Set(entry.cursor === null ? ids : [...(AB.favorites || []), ...ids]);
 favoritesChanged();
}
/* The artists a page's cards name, for the artist page of one that cannot open. */
function noteArtists(items) {
 for (const it of items) {
  if (it.kind === 'shelf') noteArtists(shelfCards(it));
  else if (it.ref?.kind === 'artist' && it.catalogId) noteArtistName(it.catalogId, it.title);
 }
}
export function onAppleBrowsePage(p) {
 const page = cleanBrowsePage(p);
 const pend = page && pendingOf(page.id);
 if (!pend) return;
 const {entry, quiet, mode} = pend;
 // A page from another account or storefront is never shown: its rows are dropped and the list can be asked again.
 if (!appleConnected() || page.generation !== AB.gen || pend.gen !== AB.gen) { fail(entry, mode, 'stale'); return; }
 if (page.view !== entry.view || !sameRef(page.detail, entry.detail)) { fail(entry, mode, 'unavailable'); return; }
 if (mode === 'more' && entry.collection && (entry.collection.key !== page.collection.key || entry.collection.revision !== page.collection.revision)) { fail(entry, mode, 'stale'); return; }
 retire(entry);
 noteArtists(page.items);
 const oldSongs = mode === 'more' ? null : entry.songs;
 if (mode !== 'more') entry.songs = new Set();
 const ordered = ORDERED.includes(entry.view);
 const seen = new Set(mode === 'more' ? entry.items.map(it => itemKey(it, ordered)) : []);
 const fresh = [], rows = listRows(entry.view), pages = listPages(entry.view), before = entry.items.length;
 // A page of favorites can overlap the one before it (the host reads on behind a page Apple did not link). A song from an
 // earlier page is not listed again.
 const known = new Set(mode === 'more' && entry.view === 'favorites' ? entry.items.map(it => itemKey(it, false)) : []);
 for (const it of page.items) { const k = itemKey(it, ordered); if (seen.has(k) || known.has(itemKey(it, false))) continue; seen.add(k); fresh.push(adopt(it, entry)); }
 entry.collection = page.collection;
 if (mode !== 'more' || pend.genreKey) entry.genreKey = pend.genreKey;
 /* The wire cannot distinguish upstream exhaustion from frame trimming, a short page or the UI list cap, since all
    can remove the cursor. The display cursor only decides whether Load more is offered; counts, actions and detail
    totals always stay bounded. rawCursor keeps the host page's cursor separate for recovery scans, which never treat
    a cleared display cursor or an absent raw cursor as proof of exhaustion. */
 entry.rawCursor = page.cursor;
 if (mode !== 'more') entry.total = page.total ?? null;
 else if (page.total !== undefined) entry.total = page.total;
 if (mode === 'more') {
  const room = Math.max(0, rows - entry.items.length), added = fresh.slice(0, room);
  entry.focusFrom = added.length ? entry.items.length : -1;
  entry.items = entry.items.concat(added);
  entry.doneAt = Date.now();
  entry.pages = (entry.pages || 1) + 1;
  // A page that added nothing is no verified progress, and the page-count cap stops Load more even when short pages
  // left the list under its row cap: the worker retires a cached page per page loaded, not per 25 rows.
  entry.cursor = added.length && entry.items.length < rows && entry.pages < pages ? page.cursor : null;
  entry.more = 'idle'; entry.moreError = null;
  // A page the sidebar followed on its own moves no focus and says nothing: nobody asked for it.
  if (quiet) entry.focusFrom = -1;
  else announce(added.length ? added.length + (added.length === 1 ? ' item' : ' items') + ' added' : 'No more items');
 } else {
  entry.items = fresh.slice(0, rows);
  entry.doneAt = Date.now();
  entry.state = 'done'; entry.error = null; entry.more = 'idle'; entry.moreError = null; entry.focusFrom = -1; entry.staleTries = 0;
  entry.pages = 1;
  entry.cursor = entry.items.length < rows && entry.pages < pages ? page.cursor : null;
  purgeSongs(oldSongs);
 }
 if (entry.view === 'favorites') noteFavorites(entry);
 const sidebar = isSidebar(entry);
 const hasSaved = savedRecords().length > 0;
 if (hasSaved) { relinkSaved(); syncAppleSidebar(); }
 if (sidebar) { clearSideRetry(); syncAppleSidebar(); }
 const after = entry.after; entry.after = [];
 const held = holdRedraw(entry, mode, quiet, before);
 if (!held && !(mode === 'more' && entry.items.length > before && pageRegion(entry) !== null && drawMoreSongs(entry, before))) repaintFor(entry);
 if (mode === 'more' && !quiet) focusRow(entry);
 for (const run of after) run(entry);
 if (sidebar && AB.cols.get(entry.key) === entry) {
  followSidebar(entry);
  countSideProgress(entry);
 } else if (!sidebar && AB.cols.get(entry.key) === entry) {
  autoFollow(entry);
 }
}
export function onAppleBrowseFailed(p) {
 const f = cleanBrowseFailed(p);
 const pend = f && pendingOf(f.id);
 if (!pend) return;
 const {entry, mode} = pend;
 fail(entry, mode, !appleConnected() || f.generation !== AB.gen || pend.gen !== AB.gen ? 'stale' : f.code);
}

/* Covers that arrive close together are drawn in one redraw. */
export const BROWSE_COUNT_REPAINT_MS = 150;

/* ---------- Covers ----------
   A row or card that carried artKey has a cover the host names by token (ui/artRegistry.js). It belongs to the one item that
   carried that key with that occurrence key (song) or reference id (card). A card keeps its path on the item; a song row gives
   it to its page song as a thumbnail, so the row, its card, the player bar and Now playing draw it, while the art of the live
   queue entry still wins for that entry. Everything is in memory and goes with its list, account or sign-out. */
const ownsArt = (it, a) => it.artKey === a.artKey && (it.kind === 'song' ? it.key === a.resourceId : it.kind === 'card' && it.ref.id === a.resourceId);
/* Everything on a shelf that has a cover: its cards and songs, and the artist its title names. */
export const shelfCards = shelf => shelf.artist ? [...shelf.items, shelf.artist] : shelf.items;
export function artItem(entry, a) {
 for (const it of entry.items) {
  if (it.kind === 'shelf') { for (const x of shelfCards(it)) if (ownsArt(x, a)) return x; } else if (ownsArt(it, a)) return it;
 }
 return null;
}
/* A real count from the host for one playlist card of a live page: update every matching cached entry, its sidebar rows
   and the visible page. Never makes up a count; a page outside the current collection or revision is ignored. */
export function onAppleBrowseMeta(p) {
 const m = cleanBrowseMeta(p);
 if (!m || !appleConnected() || AB.gen === null || m.generation !== AB.gen) return;
 let changed = false;
 for (const entry of AB.cols.values()) {
  const c = entry.collection;
  if (!c || c.key !== m.collection.key || c.revision !== m.collection.revision) continue;
  for (const it of entry.items) {
   if (it.kind === 'card' && it.ref.id === m.resourceId && it.trackCount !== m.trackCount) {
    it.trackCount = m.trackCount; changed = true; AB.countDirty.add(entry);
   }
  }
 }
 if (!changed) return;
 syncAppleSidebar(true);
 if (AB.countTimer) return;
 AB.countTimer = setTimeout(repaintCounts, BROWSE_COUNT_REPAINT_MS);
}

/* Draws the page again when it shows a collection that got counts: Home, an Apple list, a Library section or Liked. */
function repaintCounts() {
 AB.countTimer = 0;
 const dirty = [...AB.countDirty];
 AB.countDirty.clear();
 // The sidebar rows take them first, without a page redraw, and so do saved rows matched to a card in any loaded list.
 if (dirty.some(isSidebar) || (dirty.length && savedRecords().length)) syncAppleSidebar(true);
 if (route.name === 'appleList' || dirty.some(e => pageRegion(e) !== null)) renderView({keepFocus: true});
}
/* The cover of an album or playlist card the page has loaded, for the header of its list page; undefined when none has one. */
export function cardArt(ref) {
 const k = refKey(ref);
 for (const entry of AB.cols.values()) {
  for (const it of entry.items) {
   for (const x of it.kind === 'shelf' ? it.items : [it]) if (x.kind === 'card' && x.art && refKey(x.ref) === k) return x.art;
  }
 }
 return AB.cardArt.get(k);
}

/* The name of that cover, so the header can ask for it once the list of the card is gone. */
export function cardToken(ref) {
 const k = refKey(ref);
 for (const entry of AB.cols.values()) {
  for (const it of entry.items) {
   for (const x of it.kind === 'shelf' ? it.items : [it]) if (x.kind === 'card' && x.artToken && refKey(x.ref) === k) return x.artToken;
  }
 }
 return AB.cardToken.get(k);
}

/* A new generation voids every page, cursor, handle and pending request of the old one. It also voids the artist links of
   songs the page keeps (the queue, a search, an artist page): the host forgets the artists it named when the account changes
   or signs in again, so a kept link would open nothing or another account's artist. AB.seen is the last generation the page
   saw at all, kept across a disconnect, so a reconnect under a new generation is caught too; the first one of a run replaces
   nothing. The host names the artists again with the next page or search that shows those songs. */
export function onAppleBrowseState(p) {
 const st = cleanBrowseState(p);
 if (!st) return;
 if (AB.seen !== null && st.generation !== AB.seen) forgetArtistLinks();
 AB.seen = st.generation;
 // The first generation after connecting replaces no account, so what the page already asked for under it stays.
 if (st.generation !== AB.gen) { dropBrowse(AB.gen !== null); AB.gen = st.generation; }
 AB.enabled = st.enabled;
 if (!st.enabled.search && colOf('search')) {
  const old = colOf('search');
  retire(old); AB.cols.delete(old.key); purgeSongs(old.songs);
 }
 if (!viewOn(SIDEBAR_VIEW)) dropSidebar();
 leaveDeadRoutes();
 syncAppleSidebar();
 if (route.name === 'home' || route.name === 'appleGenres' || route.name === 'appleList' || route.name === 'appleArtist' || route.name === 'library' || route.name === 'liked' || route.name === 'search') renderView({keepFocus: true});
}

/* Clears every Apple Music page, pending request, list and row the account gave, and its large covers. */
export function dropBrowse(accountEnded = true) {
 for (const entry of AB.cols.values()) retire(entry);
 clearTimeout(AB.countTimer); AB.countTimer = 0; AB.countDirty.clear();
 // The sidebar's Apple rows, their last good read and quiet retry go with the generation; their play order with the account.
 clearSideRetry(); AB.sideRetries = 0; AB.sideBest = 0; AB.sideLast = [];
 // Large covers go with the account generation too: the host forgot them and their requests.
 if (accountEnded) { dropHiRes(); AB.played.clear(); savedRefs.clear(); clearSavedSession(); }
 AB.cols.clear(); AB.favorites = null; AB.pending.clear(); AB.announced.clear();
 AB.origins.clear(); AB.cardArt.clear(); AB.cardToken.clear();
 clearReg();
 favoritesChanged();
 purgeSongs();
}

/* Called when the account stops being connected (apple.js). Nothing is read again until the host confirms the account with
   a new appleBrowseState, which it sends after every authorization. */
export function onAppleDisconnected() {
 dropBrowse();
 AB.gen = null; AB.enabled = null;
 leaveDeadRoutes();
 syncAppleSidebar();
}
/* An Apple list in history belongs to one account generation. When that ends the route returns to Home and the history
   forgets it, so Back never opens a page of another account. An Apple Library or Liked view left in history returns to
   its local parent when the account is gone: Library comes back on this PC and Liked songs on All. */
export const listRouteValid = r => !!r && r.name === 'appleList' && appleConnected() && AB.gen !== null && r.gen === AB.gen && viewOn(r.view);
function leaveDeadRoutes() {
 const apple = appleConnected() && AB.gen !== null;
 const dead = x => x.route && ((x.route.name === 'appleList' && !listRouteValid(x.route)) ||
  (!apple && ((x.route.name === 'library' && x.route.source === 'apple') || (x.route.name === 'liked' && x.route.filter === 'apple'))));
 backStack.splice(0, backStack.length, ...backStack.filter(x => !dead(x)));
 fwdStack.splice(0, fwdStack.length, ...fwdStack.filter(x => !dead(x)));
 if (route.name === 'appleList' && !listRouteValid(route)) { setRoute({name: 'home'}); renderView({keepFocus: true}); pruneOrigins(); return; }
 if (!apple && route.name === 'library' && route.source === 'apple') { setRoute({name: 'library', source: 'pc'}); renderView({keepFocus: true}); }
 else if (!apple && route.name === 'liked' && route.filter === 'apple') { setRoute({name: 'liked', filter: 'all'}); renderView({keepFocus: true}); }
 pruneOrigins();
}
