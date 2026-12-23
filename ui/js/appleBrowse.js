// Browse entry point for the host, views and event handlers. Keep the public names here so callers can use one module.

import {A} from './host.js';
import {playStation} from './appleStation.js';
import {isSavedAppleId} from './logic/appleLibrary.js';
import {BROWSE_LINES} from './logic/appleText.js';
import {closeMenu} from './ui/menu.js';
import {renderView} from './views/index.js';
import {AB, COL_LIMIT, HOME_FEEDS, LIST_MAX_PAGES, LIST_PAGE_ROWS, MAX_LIST_ITEMS, SIDEBAR_VIEW, browseOn, browseSupported, cardOrigin, clearReg, colKey, colOf, detailViewOf, homeOn, isStaleCode, likedLibraryOn, listRoute, openList, reg, regOf, viewOn} from './browse/collections.js';
import {appleSavedRecords} from './browse/savedPlaylists.js';
import {announce, announceLoading, pageRegion} from './browse/pageUpdates.js';
import {FAVORITES_FRESH_MS, BROWSE_FOLLOW_MS, BROWSE_TIMEOUT_MS, HOME_FOLLOW_MAX_PAGES, HOME_GROUP_TARGET, LIBRARY_FIRST_TARGET, LIBRARY_FOLLOW_MAX_PAGES, RECOVERY_MAX_PAGES, SIDEBAR_MAX_PAGES, SIDEBAR_RETRIES, SIDEBAR_RETRY_MS, ensureCol, ensureHome, ensureLibrary, ensureLiked, followScroll, refreshLiked, request, requestCatalog, retryCol, retrySidebarPlaylists, syncAppleSidebar} from './browse/requests.js';
import {BROWSE_COUNT_REPAINT_MS, artItem, cardArt, cardToken, dropBrowse, itemKey, listRouteValid, onAppleBrowseFailed, onAppleBrowseMeta, onAppleBrowsePage, onAppleBrowseState, onAppleDisconnected} from './browse/responses.js';
import {PLAYED_LIMIT, actCollection, appleContextTarget, arrangedItems, itemMenu, noteApplePlayed, openAppleAlbumContextMenu, openAppleArtistContextMenu, openApplePlaylistContextMenu, openSavedPlaylist, playLoaded, playLoadedNow, removeApplePlaylist, rowStartOf, saveApplePlaylist, sidebarCard} from './browse/actions.js';

export {AB, COL_LIMIT, HOME_FEEDS, LIST_MAX_PAGES, LIST_PAGE_ROWS, MAX_LIST_ITEMS, SIDEBAR_VIEW, browseOn, browseSupported, clearReg, colKey, colOf, homeOn, isStaleCode, likedLibraryOn, listRoute, openList, reg, regOf, viewOn};
export {appleSavedRecords};
export {announce, announceLoading, pageRegion};
export {FAVORITES_FRESH_MS, BROWSE_FOLLOW_MS, BROWSE_TIMEOUT_MS, HOME_FOLLOW_MAX_PAGES, HOME_GROUP_TARGET, LIBRARY_FIRST_TARGET, LIBRARY_FOLLOW_MAX_PAGES, RECOVERY_MAX_PAGES, SIDEBAR_MAX_PAGES, SIDEBAR_RETRIES, SIDEBAR_RETRY_MS, ensureCol, ensureHome, ensureLibrary, ensureLiked, followScroll, refreshLiked, request, requestCatalog, retryCol, retrySidebarPlaylists, syncAppleSidebar};
export {BROWSE_COUNT_REPAINT_MS, artItem, cardArt, cardToken, dropBrowse, itemKey, listRouteValid, onAppleBrowseFailed, onAppleBrowseMeta, onAppleBrowsePage, onAppleBrowseState, onAppleDisconnected};
export {PLAYED_LIMIT, actCollection, appleContextTarget, noteApplePlayed, openAppleAlbumContextMenu, openAppleArtistContextMenu, openApplePlaylistContextMenu, playLoaded, removeApplePlaylist, saveApplePlaylist, sidebarCard};

const cardOpenable = item => !!(item && item.kind === 'card' && item.ref && detailViewOf(item.ref));

/* A Home shelf's arrows scroll it by most of its width. An arrow at an end is aria-disabled and does nothing. */
export function syncShelfNav(shelf) {
 const sec = shelf && shelf.closest ? shelf.closest('.sec') : null;
 if (!sec) return;
 const prev = sec.querySelector('[data-act="shelfScroll"][data-dir="-1"]'), next = sec.querySelector('[data-act="shelfScroll"][data-dir="1"]');
 const room = shelf.scrollWidth - shelf.clientWidth;
 // Arrived where an arrow was sending it: nothing is left to finish after a redraw.
 const sk = shelf.dataset && shelf.dataset.sk, goal = sk ? SHELF_MEM.goal.get(sk) : null;
 if (goal && Math.abs(shelf.scrollLeft - goal.left) <= 1) SHELF_MEM.goal.delete(sk);
 if (prev) prev.setAttribute('aria-disabled', shelf.scrollLeft <= 1 ? 'true' : 'false');
 if (next) next.setAttribute('aria-disabled', shelf.scrollLeft >= room - 1 ? 'true' : 'false');
}
/* Where each Home shelf's row was scrolled, by the shelf's own key, so a redraw (a cover, a followed page, a resize) or coming
   back to Home draws it where the listener left it. It belongs to one account generation and is dropped with it. A column
   count change keeps the first card in view rather than the pixel offset. */
const SHELF_MEM = {gen: null, drawn: null, pos: new Map(), goal: new Map()};
const shelfMemFor = () => { if (SHELF_MEM.gen !== AB.gen) { SHELF_MEM.gen = AB.gen; SHELF_MEM.pos.clear(); SHELF_MEM.goal.clear(); } return SHELF_MEM.pos; };
const shelfBehavior = () => document.documentElement.classList.contains('reduce-motion') ? 'auto' : 'smooth';
const GLIDE_MS = 1000;
const shelvesIn = v => v && typeof v.querySelectorAll === 'function' ? Array.from(v.querySelectorAll('.shelf.hs[data-sk]')) : [];
/* Call before the view's markup is replaced. A page with no scrolling shelves leaves what was saved alone. */
export function saveShelves(v) {
 const list = shelvesIn(v);
 if (!list.length) return;
 const mem = shelfMemFor();
 // Rows drawn for another account are never saved under this one.
 if (SHELF_MEM.drawn !== AB.gen) return;
 for (const s of list) {
  const kids = s.children || [], base = kids[0] ? kids[0].offsetLeft : 0;
  let first = 0;
  for (let i = 0; i < kids.length; i++) if (kids[i].offsetLeft - base + kids[i].offsetWidth > s.scrollLeft + 1) { first = i; break; }
  mem.set(s.dataset.sk, {left: s.scrollLeft, first, cols: s.dataset.cols});
 }
}
/* Call after the new markup is in and --cols is set: puts each row back, without animation, and brings its arrows in step. */
export function restoreShelves(v) {
 const list = shelvesIn(v);
 if (!list.length) return;
 const mem = shelfMemFor();
 SHELF_MEM.drawn = AB.gen;
 for (const s of list) {
  const m = mem.get(s.dataset.sk);
  if (m) {
   const kids = s.children || [];
   s.scrollLeft = m.cols === s.dataset.cols ? m.left : kids[m.first] ? kids[m.first].offsetLeft - kids[0].offsetLeft : 0;
  }
  syncShelfNav(s);
  // An arrow's glide was cut short by this redraw: carry on to where it was going (the same column count only).
  const goal = SHELF_MEM.goal.get(s.dataset.sk);
  if (goal && m && m.cols === s.dataset.cols && Date.now() - goal.at < GLIDE_MS && Math.abs(s.scrollLeft - goal.left) > 1 && typeof s.scrollTo === 'function') s.scrollTo({left: goal.left, behavior: shelfBehavior()});
  else if (goal && !(Date.now() - goal.at < GLIDE_MS)) SHELF_MEM.goal.delete(s.dataset.sk);
 }
}
/* Clicks on Apple controls. True when the action was one of these. */
export function browseAct(act, el) {
 if (act === 'shelfScroll') {
  const sec = el.closest ? el.closest('.sec') : null, shelf = sec ? sec.querySelector('.shelf.hs') : null;
  if (!shelf || el.getAttribute('aria-disabled') === 'true' || typeof shelf.scrollBy !== 'function') return true;
  const step = Math.max(1, Math.floor(shelf.clientWidth * 0.9)), delta = (el.dataset.dir === '-1' ? -1 : 1) * step;
  // A redraw while the row glides would stop it where it is: remember where it was going, and finish the trip after the redraw.
  const sk = shelf.dataset && shelf.dataset.sk;
  if (sk) SHELF_MEM.goal.set(sk, {left: Math.max(0, Math.min(shelf.scrollWidth - shelf.clientWidth, shelf.scrollLeft + delta)), at: Date.now()});
  shelf.scrollBy({left: delta, behavior: shelfBehavior()});
  return true;
 }
 const x = regOf(el);
 switch (act) {
  // A sidebar row opens its Apple playlist page exactly as its Library card does, with the read as the card's owner.
  case 'appleSidebarOpen': {
   const id = el && el.dataset ? el.dataset.id : undefined;
   if (isSavedAppleId(id)) { openSavedPlaylist(id); return true; }
   const found = sidebarCard(id);
   if (found && cardOpenable(found.card)) openList(detailViewOf(found.card.ref), found.card.ref, found.card.title, found.card.subtitle, cardOrigin(found.entry, found.card), found.card.genre);
   return true;
  }
  case 'appleSidebarRetry': retrySidebarPlaylists(); return true;
  case 'appleOpen': {
   const it = x && x.item;
   if (cardOpenable(it)) openList(detailViewOf(it.ref), it.ref, it.title, it.subtitle, cardOrigin(x.entry, it), it.genre);
   return true;
  }
  case 'appleGenreOpen': {
   const it = x && x.item;
   if (it && it.kind === 'card' && it.ref && it.ref.kind === 'genre' && viewOn('charts')) openList('charts', it.ref, it.title, BROWSE_LINES.mostPlayed, cardOrigin(x.entry, it));
   return true;
  }
  case 'applePlay': {
   if (!x || !x.item) return true;
   const it = x.item;
   if (it.kind === 'song') {
    if (it.availability === 'playable') A.playSong(it.sid);
   } else if (it.kind === 'card' && it.ref.kind === 'station') {
    playStation(it);
   } else if (it.kind === 'card' && (it.ref.kind === 'album' || it.ref.kind === 'playlist')) {
    actCollection(it.ref, it.title, {}, cardOrigin(x.entry, it));
   }
   return true;
  }
  case 'appleMore': {
   if (!x || (!x.item && !x.collection)) return true;
   if (el.getAttribute('aria-expanded') === 'true') { closeMenu(true); return true; }
   itemMenu(el, x); return true;
  }
  case 'applePlayRow': {
   if (!x || !x.item || x.item.availability !== 'playable' || !x.entry) return true;
   const at = rowStartOf(x.entry, x.item, arrangedItems(x.entry));
   if (at >= 0) playLoadedNow(x.entry, x.title, {at, view: true});
   return true;
  }
  case 'appleSeeAll': if (x && x.see) openList(x.see.view, x.see.ref, x.see.title, null, x.see.owner || null); return true;
  case 'appleListPlay': case 'appleListShuffle': if (x && x.entry) playLoaded(x.entry, x.title, {shuffle: act === 'appleListShuffle', view: true}); return true;
  case 'appleLoadMore': if (x && x.entry && request(x.entry, 'more')) renderView({keepFocus: true}); return true;
  case 'browseRetry': {
   const entries = x && x.entries ? x.entries : [];
   let any = false;
   for (const e of entries) if (retryCol(e)) any = true;
   if (any) {
    if (entries.some(e => e.state === 'loading')) { const region = entries.map(pageRegion).find(Boolean) || entries[0].key; announceLoading(region); }
    renderView({keepFocus: true});
   }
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
