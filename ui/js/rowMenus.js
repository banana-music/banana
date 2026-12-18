import {A} from './host.js';
import {appleContextTarget, openApplePlaylistContextMenu} from './appleBrowse.js';
import {openSongContextMenu} from './actions.js';
import {duplicatePlaylist, openPlaylistEditor} from './playlistEditing.js';
import {playlistRows} from './providers.js';
import {go, route} from './router.js';
import {isSc} from './soundcloud.js';
import {Lib, song} from './state.js';
import {openMenu} from './ui/menu.js';

/* ---------- Context menus for rows that are not Apple browse rows ----------
   Songs reuse the shared song menu in actions.js. Local playlists offer Play, Shuffle, Add to queue when at least one
   song can play, and Open unless that playlist is already on screen. Apple playlist cards, headers and sidebar rows are
   resolved by appleBrowse.js. Text fields, search inputs and contenteditable titles keep the browser's own menu. */
export function isNativeContextTarget(t) {
 if (!t) return false;
 if (t.isContentEditable) return true;
 if (typeof t.closest !== 'function') return false;
 return !!t.closest('input, textarea, select, [contenteditable="true"], [contenteditable="plaintext-only"], [contenteditable=""]');
}

export function localPlaylistTarget(el) {
 if (!el || typeof el.closest !== 'function') return null;
 const card = el.closest('.plrow[data-act="go"][data-route="playlist"], .plcard[data-act="go"][data-route="playlist"]');
 if (card) return card.dataset.id && Lib.playlists.has(card.dataset.id) ? {id: card.dataset.id, anchor: card} : null;
 // The redesigned search grid draws local playlist cards as .findCard with a go-to-playlist open button.
 const find = el.closest('.findCard');
 if (find) {
  const open = typeof find.querySelector === 'function' ? find.querySelector('.findOpen') : null;
  const d = open && open.dataset;
  if (d && d.act === 'go' && d.route === 'playlist' && d.id && Lib.playlists.has(d.id)) return {id: d.id, anchor: open};
 }
 const col = el.closest('.colhead');
 if (col) {
  const more = typeof col.querySelector === 'function' ? col.querySelector('button[data-act="more"][data-kind="playlist"]') : null;
  if (more && more.dataset.id && Lib.playlists.has(more.dataset.id)) return {id: more.dataset.id, anchor: more};
 }
 return null;
}

export function localPlaylistMenuItems(id, opts = {}) {
 const p = Lib.playlists.get(id);
 if (!p) return [];
 const view = playlistRows(p, songId => Lib.songs.get(songId));
 const playable = view.playableIds.length > 0;
 const current = opts.current === undefined ? route.name === 'playlist' && route.id === id : !!opts.current;
 const items = [];
 if (playable) items.push({id: 'play', label: 'Play'}, {id: 'shuffle', label: 'Shuffle'}, {id: 'queue', label: 'Add to queue'});
 if (!current) items.push({id: 'open', label: 'Open'});
 if (p.local) items.push('-', {id: 'edit', label: 'Edit details'}, {id: 'duplicate', label: 'Duplicate'});
 return items;
}

export function runLocalPlaylistPick(id, pick) {
 const p = Lib.playlists.get(id);
 if (!p) return false;
 if (pick === 'play' || pick === 'shuffle') {
  A.playList(p.songIds, 0, {kind: 'playlist', id, title: p.title}, pick === 'shuffle');
  return true;
 }
 if (pick === 'queue') { A.addToQueue(p.songIds, p); return true; }
 if (pick === 'open') { go({name: 'playlist', id}); return true; }
 if (pick === 'duplicate' && p.local) { duplicatePlaylist(id); return true; }
 if (pick === 'edit' && p.local) { openPlaylistEditor(id); return true; }
 return false;
}

export function openLocalPlaylistContextMenu(id, at, opts = {}) {
 const items = localPlaylistMenuItems(id, opts);
 if (!items.length) return false;
 openMenu(null, items, {at, returnTo: opts.returnTo || null, onPick: pick => runLocalPlaylistPick(id, pick)});
 return true;
}

/* Opens the right menu for a right-click or Shift+F10/Menu key on `el`; false means native behaviour stays. */
export function openContextMenuFor(el, at, opts = {}) {
 if (!el || isNativeContextTarget(el)) return false;
 const apple = appleContextTarget(el);
 if (apple) {
  if (apple.kind === 'song') return openSongContextMenu(apple.id, at, {playable: apple.playable, returnTo: opts.returnTo || apple.anchor});
  if (apple.kind === 'playlist') return openApplePlaylistContextMenu(apple, at, {returnTo: opts.returnTo || apple.anchor});
 }
 const songEl = typeof el.closest === 'function' ? el.closest('[data-song]') : null;
 if (songEl) {
  const id = songEl.dataset.song;
  if (!id || isSc(id) || !song(id)) return false;
  const unavailable = songEl.dataset.unavailable === 'true' || !!(songEl.classList && songEl.classList.contains('off'));
  const playlist = route.name === 'playlist' ? Lib.playlists.get(route.id) : null;
  const tr = typeof songEl.closest === 'function' ? songEl.closest('.tt tbody tr') : null;
  const index = tr && tr.dataset ? Number(tr.dataset.i) : NaN;
  const playlistEdit = playlist && playlist.local && tr && Number.isInteger(index) && index >= 0
   ? {id: playlist.id, title: playlist.title, index, count: Array.isArray(playlist.songIds) ? playlist.songIds.length : 0} : null;
  return openSongContextMenu(id, at, playlistEdit ? {playable: !unavailable, returnTo: opts.returnTo || songEl, playlistEdit} : {playable: !unavailable, returnTo: opts.returnTo || songEl});
 }
 const list = localPlaylistTarget(el);
 if (list) return openLocalPlaylistContextMenu(list.id, at, {returnTo: opts.returnTo || list.anchor});
 return false;
}
