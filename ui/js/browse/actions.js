// Playlist edits, playback and menus for the cards and rows on screen.

import {appleConnected} from '../apple.js';
import {A} from '../host.js';
import {APPLE_ROW_PREFIX, SAVED_APPLE_MAX, appleRowId, appleTwins, cleanSavedApplePlaylists, isSavedAppleId, savedCatalogId, savedMetaMatches, savedPlaylistFor} from '../logic/appleLibrary.js';
import {BROWSE_LINES} from '../logic/appleText.js';
import {cleanGenre, cleanRef, genreFromSubtitle, isCatalogId, refKey, sameRef} from '../logic/appleWire.js';
import {appleItemFields, appleItemText, arrangeList} from '../logic/listTools.js';
import {go, route} from '../router.js';
import {save, store} from '../state.js';
import {openSongContextMenu} from '../actions.js';
import {appleFavoriteItem, appleLibraryOn, applePlaylistRights, favoriteOnApple, openAppleDelete, openAppleRename, saveAppleAlbum, unfavoriteOnApple} from '../appleLibraryWrites.js';
import {icon} from '../ui/icons.js';
import {openMenu} from '../ui/menu.js';
import {toast} from '../ui/toast.js';
import {AB, SIDEBAR_VIEW, cardOrigin, colKey, colOf, detailViewOf, newEntry, openList, regOf, sideItems, touch, viewOn} from './collections.js';
import {isCatalogPlaylist, livePlaylistCards, playlistSaveInfo, savedPlaylistTarget, savedRecords, savedRefs} from './savedPlaylists.js';
import {request, syncAppleSidebar} from './requests.js';

export const PLAYED_LIMIT = 200;

/* Playing an Apple library playlist moves its sidebar row up in Recently played. Kept per playlist reference, so two
   playlists with the same name never share a play; a refresh gives every playlist a new reference, so each play also keeps
   its twin key (logic/appleLibrary.js). Two plays never share a time. Memory only, cleared with the account. */
export function noteApplePlayed(ref) {
 const e = colOf(SIDEBAR_VIEW);
 if (!e || !ref) return;
 const k = refKey(ref);
 const twins = appleTwins(sideItems(e)), twin = twins.get(k);
 if (twin === undefined) return;
 // A play kept under the reference this playlist had before a refresh is replaced by this one.
 for (const [key, rec] of [...AB.played]) if (key === k || (rec.twin === twin && !twins.has(key))) AB.played.delete(key);
 AB.playedAt = Math.max(Date.now(), AB.playedAt + 1);
 AB.played.set(k, {at: AB.playedAt, twin});
 while (AB.played.size > PLAYED_LIMIT) AB.played.delete(AB.played.keys().next().value);
 syncAppleSidebar();
}
/* The card behind a sidebar row id, with its entry, or null when the row is no longer there. A row kept from the last good
   read opens with its own reference; those go with the account generation, so a row of another account never resolves. */
export function sidebarCard(id) {
 const e = colOf(SIDEBAR_VIEW);
 if (!e || !viewOn(SIDEBAR_VIEW) || typeof id !== 'string' || !id.startsWith(APPLE_ROW_PREFIX)) return null;
 const card = sideItems(e).find(it => it.kind === 'card' && it.ref.kind === 'playlist' && appleRowId(it.ref) === id);
 return card ? {entry: e, card} : null;
}

export function saveApplePlaylist(item) {
 const ref = cleanRef(item && item.ref);
 if (!isCatalogPlaylist(ref)) return null;
 const catalogId = isCatalogId(item && item.catalogId) ? item.catalogId : null;
 const info = {ref, title: item.title, subtitle: item.subtitle || null, genre: item.genre, trackCount: item.trackCount ?? null, catalogId};
 const title = String(info.title || '').trim().slice(0, 200);
 if (!title) return null;
 const subtitle = typeof info.subtitle === 'string' && info.subtitle.trim() ? info.subtitle.trim().slice(0, 512) : null;
 const saved = savedRecords();
 const card = {kind: 'card', ref, title, subtitle};
 if (catalogId) card.catalogId = catalogId;
 // The exact record already bound to this live card in this run.
 let rec = saved.find(r => {
  const bound = cleanRef(savedRefs.get(r.id) || null);
  return isCatalogPlaylist(bound) && sameRef(bound, ref) && savedMetaMatches(r, card);
 }) || null;
 // The same stable catalog playlist under a current-run reference.
 if (!rec && catalogId) rec = saved.find(r => savedCatalogId(r) === catalogId && savedMetaMatches(r, card)) || null;
 // An explicit re-save may bind a metadata-only record, but never one already bound to a different live card and never
 // one that already holds a stable id that this card cannot confirm.
 if (!rec) {
  rec = saved.find(r => {
   if (isCatalogId(r.catalogId)) return false;
   const bound = cleanRef(savedRefs.get(r.id) || null);
   if (isCatalogPlaylist(bound) && !sameRef(bound, ref)) return false;
   return savedMetaMatches(r, card);
  }) || null;
 }
 if (!rec) {
  if (saved.length >= SAVED_APPLE_MAX) {
   const oldest = saved.reduce((min, r, i) => r.savedAt < saved[min].savedAt ? i : min, 0);
   const [gone] = saved.splice(oldest, 1);
   if (gone) savedRefs.delete(gone.id);
  }
  const n = saved.reduce((max, r) => Math.max(max, Number(r.id.slice('appleSaved:'.length)) || 0), 0) + 1;
  rec = {id: 'appleSaved:' + n, title, subtitle, trackCount: Number.isInteger(info.trackCount) && info.trackCount > 0 && info.trackCount < 100000 ? info.trackCount : null, savedAt: Date.now(), catalog: true};
  if (catalogId) rec.catalogId = catalogId;
  saved.push(rec);
 } else {
  rec.catalog = true;
  if (!isCatalogId(rec.catalogId) && catalogId) rec.catalogId = catalogId;
  if (rec.trackCount == null && Number.isInteger(info.trackCount) && info.trackCount > 0) rec.trackCount = info.trackCount;
 }
 const genre = cleanGenre(info.genre) || genreFromSubtitle(rec.subtitle);
 if (genre) rec.genre = genre;
 // This reference came from the live item in this run and its title/subtitle matched the saved record.
 savedRefs.set(rec.id, ref);
 store.appleSaved = cleanSavedApplePlaylists(saved);
 save();
 syncAppleSidebar();
 return rec;
}
export function removeApplePlaylist(item) {
 const saved = savedRecords();
 const rec = savedPlaylistFor(saved, item, savedRefs, livePlaylistCards());
 if (!rec) return false;
 savedRefs.delete(rec.id);
 store.appleSaved = cleanSavedApplePlaylists(saved.filter(r => r.id !== rec.id));
 save();
 syncAppleSidebar();
 return true;
}

function removeSavedById(id) {
 const saved = savedRecords();
 if (!saved.some(r => r.id === id)) return false;
 savedRefs.delete(id);
 store.appleSaved = cleanSavedApplePlaylists(saved.filter(r => r.id !== id));
 save();
 syncAppleSidebar();
 return true;
}
export function openSavedPlaylist(id) {
 const target = savedPlaylistTarget(id);
 if (!target) return;
 const {rec, ref, item, origin} = target;
 // A saved record after a restart has no live match and no reference this run issued: fail locally, never send an old ref.
 if (!isCatalogPlaylist(ref)) { toast(BROWSE_LINES.itemGone); return; }
 if (ref && !savedRefs.has(id)) savedRefs.set(id, ref);
 openList('playlistTracks', ref, item.title || rec.title, item.subtitle ?? rec.subtitle ?? null, origin, item.genre || rec.genre);
}

/* ---------- Actions ---------- */
/* The table's visible order follows the per-list sort and filter; card/sidebar Play and Add to queue keep the whole
   loaded collection in source order, while page Play/Shuffle and row Play follow what is on screen. */
export const arrangedItems = entry => arrangeList(entry.key, entry.items, store.listSort, {textOf: appleItemText, fieldsOf: appleItemFields}).items;
const playableIdsFrom = items => items.filter(it => it.kind === 'song' && it.availability === 'playable').map(it => it.sid);
/* The row's place among the playable rows, by occurrence: a song listed twice starts from the row that was picked. */
export function rowStartOf(entry, item, items = entry.items) {
 let n = 0;
 for (const r of items) {
  if (r.kind !== 'song' || r.availability !== 'playable') continue;
  if (r === item) return n;
  n++;
 }
 // The favorites and the library songs are read again behind the rows on screen: the same song is then another item, and it is
 // listed only once.
 if (entry.view === 'favorites' || entry.view === 'librarySongs') return items.filter(r => r.kind === 'song' && r.availability === 'playable').findIndex(r => r.sid === item.sid);
 return -1;
}
/* Play or queue the loaded songs of a collection. Only rows the host gave as playable go: an upload or unavailable row is
   never sent. A collection with a further page says so, so a partial queue is never presented as the whole playlist. */
export function playLoadedNow(entry, title, {queue = false, shuffle = false, at = 0, view = false} = {}) {
 const ids = view ? playableIdsFrom(arrangedItems(entry)) : playableIdsFrom(entry.items);
 if (!ids.length) { toast(BROWSE_LINES.nothingPlayable(title)); return false; }
 if (queue) { A.addToQueue(ids); return true; }
 const start = Math.min(Math.max(0, at), ids.length - 1);
 // Every loaded song from the start (or the whole loaded list for Shuffle) is sent; a longer list arrives in paced batches.
 const sent = shuffle ? ids.length : ids.length - start;
 // The label names the slice that is played: from the picked row to the end of what is loaded here.
 const label = title + ' (' + sent + (sent === 1 ? ' song)' : ' songs)');
 // An Apple playlist or album plays only its own songs: nothing is added after it, not even by Autoplay.
 A.playList(ids, start, {kind: 'apple', id: entry.key, title: label, bounded: entry.view === 'playlistTracks' || entry.view === 'albumTracks'}, shuffle, !!at);
 if (entry.view === 'playlistTracks' && entry.detail) noteApplePlayed(entry.detail);
 return true;
}
export function playLoaded(entry, title, opts = {}) { return playLoadedNow(entry, title, opts); }
/* Play or queue an album or playlist from its card: its first page is read (or reused) and then queued through the existing
   Apple queue path. The answer must still belong to this account, or nothing plays. */
export function actCollection(ref, title, opts, origin = null) {
 const clean = cleanRef(ref);
 if (!clean || (clean.kind !== 'album' && clean.kind !== 'playlist')) return;
 const view = detailViewOf(clean);
 if (!view || !viewOn(view)) return;
 const key = colKey(view, clean);
 const existing = colOf(view, clean);
 if (origin) { AB.origins.set(key, origin); if (existing) existing.origin = origin; }
 if (existing && existing.state === 'done') { touch(existing); playLoaded(existing, title, opts); return; }
 const entry = existing || newEntry(view, clean);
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

function openAppleMenu(btn, at, items, onPick, returnTo) {
 if (btn) openMenu(btn, items, {align: 'right', returnTo: returnTo || btn, onPick});
 else openMenu(null, items, {at, returnTo: returnTo || null, onPick});
}
/* Apple's visible More buttons use the same working menus as right-click and keyboard context menus. */
export function itemMenu(btn, x) {
 if (!x) return false;
 if (x.collection) {
  const ref = cleanRef(x.collection);
  if (ref && ref.kind === 'album') return openAppleAlbumContextMenu({kind: 'album', from: 'collection', x, anchor: btn}, null, {btn});
  if (ref && ref.kind === 'playlist') return openApplePlaylistContextMenu({kind: 'playlist', from: 'collection', x, anchor: btn}, null, {btn});
  return false;
 }
 const it = x.item;
 if (!it) return false;
 if (it.kind === 'song') return it.sid ? openSongContextMenu(it.sid, null, {playable: it.availability === 'playable', btn, appleRow: x.entry ? {entry: x.entry, item: it} : null}) : false;
 if (it.kind === 'card' && it.ref && it.ref.kind === 'playlist') return openApplePlaylistContextMenu({kind: 'playlist', from: 'card', item: it, entry: x.entry, anchor: btn}, null, {btn});
 if (it.kind === 'card' && it.ref && it.ref.kind === 'album') return openAppleAlbumContextMenu({kind: 'album', from: 'card', item: it, entry: x.entry, anchor: btn}, null, {btn});
 return false;
}

/* ---------- Context menus for Apple album/artist/playlist cards, headers and sidebar rows ----------
   The row menu and the More button share the same working actions. A catalog playlist can be saved or removed from the
   sidebar; a library playlist never offers Save/Remove. A saved row with no live reference only offers removal, so no
   dead playback item appears. */
export function appleContextTarget(el) {
 if (!el || typeof el.closest !== 'function') return null;
 const rowEl = el.closest('.plrow[data-act="appleSidebarOpen"]');
 if (rowEl) {
  const id = rowEl.dataset.id;
  if (!id) return null;
  if (isSavedAppleId(id)) return {kind: 'playlist', from: 'saved', id, anchor: rowEl};
  const found = sidebarCard(id);
  if (found && found.card && found.card.kind === 'card' && found.card.ref && found.card.ref.kind === 'playlist') return {kind: 'playlist', from: 'sidebar', card: found.card, entry: found.entry, anchor: rowEl};
  return null;
 }
 const colEl = el.closest('.colhead');
 if (colEl) {
  const more = colEl.querySelector ? colEl.querySelector('[data-act="appleMore"]') : null;
  const x = regOf(more);
  const ref = x && x.collection ? cleanRef(x.collection) : null;
  if (ref && ref.kind === 'playlist') return {kind: 'playlist', from: 'collection', x, anchor: more || colEl};
  if (ref && ref.kind === 'album') return {kind: 'album', from: 'collection', x, anchor: more || colEl};
  return null;
 }
 // Artist circles open the same artist as their open button: Fans also like goes to the artist page, a library artist
 // to its albums list. A circle without either stays with the native menu.
 const circEl = el.closest('.circ');
 if (circEl) {
  const artistBtn = circEl.querySelector ? circEl.querySelector('[data-act="go"][data-route="appleArtist"]') : null;
  if (artistBtn && artistBtn.dataset && artistBtn.dataset.id) return {kind: 'artist', id: artistBtn.dataset.id, title: artistBtn.dataset.title || '', anchor: artistBtn};
  const anyEl = circEl.querySelector ? circEl.querySelector('[data-ai]') : null;
  const x = regOf(anyEl);
  if (x && x.item && x.item.kind === 'card' && x.item.ref && x.item.ref.kind === 'artist') return {kind: 'artist', from: 'card', item: x.item, entry: x.entry, anchor: anyEl || circEl};
  return null;
 }
 // The redesigned search grid draws Apple album, artist and playlist cards as .findCard. Playlists, albums and artists
 // have real working menus; local cards are handled by rowMenus.js.
 const findEl = el.closest('.findCard');
 if (findEl) {
  const artistBtn = findEl.querySelector ? findEl.querySelector('[data-act="go"][data-route="appleArtist"]') : null;
  if (artistBtn && artistBtn.dataset && artistBtn.dataset.id) return {kind: 'artist', id: artistBtn.dataset.id, title: artistBtn.dataset.title || '', anchor: artistBtn};
  const more = findEl.querySelector ? findEl.querySelector('[data-act="findOpen"], [data-act="findPlay"], [data-ai]') : null;
  const x = regOf(more);
  if (!x || !x.ref || !x.ref.kind) return null;
  if (x.ref.kind !== 'playlist' && x.ref.kind !== 'album') return null;
  const title = x.name || x.title || '';
  if (!title) return null;
  const item = {kind: 'card', ref: x.ref, title, subtitle: x.owner || x.subtitle || x.artist || null, genre: x.genre,
   trackCount: Number.isInteger(x.total) ? x.total : (Number.isInteger(x.trackCount) ? x.trackCount : null),
   catalogId: isCatalogId(x.catalogId) ? x.catalogId : null};
  return {kind: x.ref.kind, from: 'card', item, entry: null, anchor: more || findEl};
 }
 const cardEl = el.closest('.card.acard, .card.aplcard');
 if (!cardEl) return null;
 let aiEl = cardEl.querySelector ? cardEl.querySelector('[data-act="appleOpen"], [data-act="applePlay"], [data-act="appleMore"]') : null;
 if (!aiEl && cardEl.querySelector) aiEl = cardEl.querySelector('[data-ai]');
 const x = regOf(aiEl);
 if (!x || !x.item) return null;
 if (x.item.kind === 'song') return {kind: 'song', id: x.item.sid, playable: x.item.availability === 'playable' && !(cardEl.classList && cardEl.classList.contains('off')), anchor: aiEl || cardEl};
 if (x.item.kind === 'card' && x.item.ref && (x.item.ref.kind === 'playlist' || x.item.ref.kind === 'album')) return {kind: x.item.ref.kind, from: 'card', item: x.item, entry: x.entry, anchor: aiEl || cardEl};
 return null;
}
export function openApplePlaylistContextMenu(target, at, opts = {}) {
 if (!target || target.kind !== 'playlist') return false;
 let ref = null, title = '', subtitle = null, genre = null, origin = null, info = null, isDetail = false, isCurrent = false, savedId = null;
 if (target.from === 'saved') {
  savedId = target.id;
  const st = savedPlaylistTarget(savedId);
  if (st) {
   const rec = st.rec, item = st.item;
   ref = cleanRef(st.ref);
   title = (item && item.title) || rec.title || '';
   subtitle = (item && item.subtitle) || rec.subtitle || null;
   genre = (item && item.genre) || rec.genre;
   origin = st.origin;
  }
 } else if (target.from === 'collection') {
  const x = target.x;
  ref = cleanRef(x.collection);
  title = typeof x.title === 'string' ? x.title : '';
  subtitle = typeof x.sub === 'string' ? x.sub : null;
  genre = x.genre;
  info = playlistSaveInfo(x);
  isDetail = true;
  isCurrent = true;
 } else {
  const item = target.from === 'sidebar' ? target.card : target.item;
  const entry = target.entry;
  if (!item || !item.ref || item.ref.kind !== 'playlist') return false;
  ref = cleanRef(item.ref);
  if (!ref) return false;
  title = item.title || '';
  subtitle = item.subtitle || null;
  genre = item.genre;
  origin = cardOrigin(entry, item);
  info = playlistSaveInfo({item, entry});
  isCurrent = !!(route && route.name === 'appleList' && route.view === 'playlistTracks' && route.ref && sameRef(route.ref, ref));
 }
 const saved = info ? savedPlaylistFor(savedRecords(), info, savedRefs, livePlaylistCards()) : null;
 const canBrowse = !!ref && detailViewOf(ref) === 'playlistTracks' && viewOn('playlistTracks');
 const items = [];
 if (canBrowse) {
  items.push({id: 'play', label: 'Play', icon: icon('play')}, {id: 'shuffle', label: 'Shuffle', icon: icon('shuffle')}, {id: 'queue', label: BROWSE_LINES.addToQueue, icon: icon('queue')});
  if (!isDetail && !isCurrent) items.push({id: 'open', label: 'Open', icon: icon('right')});
 }
 const saveItem = savedId ? {id: 'unsave', label: BROWSE_LINES.removeFromSidebar, icon: icon('minus')}
  : info ? {id: saved ? 'unsave' : 'save', label: saved ? BROWSE_LINES.removeFromSidebar : BROWSE_LINES.savePlaylist, icon: icon(saved ? 'minus' : 'plus')} : null;
 if (saveItem) { if (items.length) items.push('-'); items.push(saveItem); }
 if (isCatalogPlaylist(ref) && appleLibraryOn()) { if (items.length && !saveItem) items.push('-'); items.push(appleFavoriteItem(ref)); }
 const rights = applePlaylistRights(ref), own = [];
 if (rights.edit) own.push({id: 'appleRename', label: 'Rename', icon: icon('edit')});
 if (rights.remove) own.push({id: 'appleDelete', label: 'Delete playlist', icon: icon('trash')});
 if (own.length) { if (items.length) items.push('-'); items.push(...own); }
 if (!items.length) return false;
 const btn = opts.btn || null;
 openAppleMenu(btn, at, items, pick => {
  if (pick === 'play') { if (canBrowse) actCollection(ref, title, {}, origin); }
  else if (pick === 'shuffle') { if (canBrowse) actCollection(ref, title, {shuffle: true}, origin); }
  else if (pick === 'queue') { if (canBrowse) actCollection(ref, title, {queue: true}, origin); }
  else if (pick === 'appleRename') openAppleRename(ref);
  else if (pick === 'appleDelete') openAppleDelete(ref);
  else if (pick === 'open' && canBrowse) { if (savedId) openSavedPlaylist(savedId); else openList('playlistTracks', ref, title, subtitle, origin, genre); }
  else if (pick === 'save' && info) saveApplePlaylist(info);
  else if (pick === 'appleFav') favoriteOnApple(ref, title);
  else if (pick === 'appleUnfav') unfavoriteOnApple(ref, title);
  else if (pick === 'unsave') { if (savedId) removeSavedById(savedId); else if (info) removeApplePlaylist(info); }
 }, opts.returnTo || btn || target.anchor || null);
 return true;
}
export function openAppleAlbumContextMenu(target, at, opts = {}) {
 if (!target || target.kind !== 'album') return false;
 let ref = null, title = '', subtitle = null, genre = null, origin = null, isDetail = false, isCurrent = false;
 if (target.from === 'collection') {
  const x = target.x;
  ref = cleanRef(x.collection);
  title = typeof x.title === 'string' ? x.title : '';
  subtitle = typeof x.sub === 'string' ? x.sub : null;
  genre = x.genre;
  isDetail = true;
  isCurrent = true;
 } else {
  const item = target.item;
  const entry = target.entry;
  if (!item || !item.ref || item.ref.kind !== 'album') return false;
  ref = cleanRef(item.ref);
  if (!ref) return false;
  title = item.title || '';
  subtitle = item.subtitle || null;
  genre = item.genre;
  origin = cardOrigin(entry, item);
  isCurrent = !!(route && route.name === 'appleList' && route.view === 'albumTracks' && route.ref && sameRef(route.ref, ref));
 }
 const canBrowse = !!ref && detailViewOf(ref) === 'albumTracks' && viewOn('albumTracks');
 const items = [];
 if (canBrowse) {
  items.push({id: 'play', label: 'Play', icon: icon('play')}, {id: 'shuffle', label: 'Shuffle', icon: icon('shuffle')}, {id: 'queue', label: BROWSE_LINES.addToQueue, icon: icon('queue')});
  if (!isDetail && !isCurrent) items.push({id: 'open', label: 'Open', icon: icon('right')});
 }
 if (ref && ref.namespace === 'catalog' && appleLibraryOn()) { if (items.length) items.push('-'); items.push({id: 'appleSave', label: 'Save to Apple Music library', icon: icon('plus')}, appleFavoriteItem(ref)); }
 if (!items.length) return false;
 const btn = opts.btn || null;
 openAppleMenu(btn, at, items, pick => {
  if (pick === 'play') { if (canBrowse) actCollection(ref, title, {}, origin); }
  else if (pick === 'shuffle') { if (canBrowse) actCollection(ref, title, {shuffle: true}, origin); }
  else if (pick === 'queue') { if (canBrowse) actCollection(ref, title, {queue: true}, origin); }
  else if (pick === 'appleSave') saveAppleAlbum(ref, title);
  else if (pick === 'appleFav') favoriteOnApple(ref, title);
  else if (pick === 'appleUnfav') unfavoriteOnApple(ref, title);
  else if (pick === 'open' && canBrowse) openList('albumTracks', ref, title, subtitle, origin, genre);
 }, opts.returnTo || btn || target.anchor || null);
 return true;
}
export function openAppleArtistContextMenu(target, at, opts = {}) {
 if (!target || target.kind !== 'artist') return false;
 const btn = opts.btn || null;
 let open;
 if (target.from === 'card') {
  // A library artist circle opens its albums list, the same page a click on the circle opens. Only while the host advertises it.
  const item = target.item, ref = item && item.ref ? cleanRef(item.ref) : null;
  if (!ref || ref.kind !== 'artist' || !viewOn(detailViewOf(ref))) return false;
  open = () => openList(detailViewOf(ref), ref, item.title, item.subtitle, cardOrigin(target.entry, item), item.genre);
 } else {
  const id = typeof target.id === 'string' ? target.id : '';
  if (!id) return false;
  open = () => go({name: 'appleArtist', id});
 }
 const items = [{id: 'open', label: 'Open', icon: icon('right')}];
 openAppleMenu(btn, at, items, pick => { if (pick === 'open') open(); }, opts.returnTo || btn || target.anchor || null);
 return true;
}
