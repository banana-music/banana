import {addSongsToPlaylist, addedText, likeableSong, newPlaylist, playlistableSong, restorePlaylistSongs, setLiked} from './actions.js';
import {A} from './host.js';
import {countLabel} from './logic/selection.js';
import {route} from './router.js';
import {ROW, clearSel, count, extendFrom, initSelection, watchSelection, rows, selectEvery, selectRow, selectedIds, sel} from './selection.js';
import {Lib, isLikedSong, isLocal, loadLibrary, save, song, store} from './state.js';
import {$} from './ui/dom.js';
import {icon} from './ui/icons.js';
import {openMenu} from './ui/menu.js';
import {toast} from './ui/toast.js';
import {renderView} from './views/index.js';
import {renderPlaylists} from './views/sidebar.js';

/* ---------- Batch actions on the selected songs (backlog item 37) ----------
   The contextual bar under the page (#selbar) shows the count and acts on the selected songs: Play, Add to queue, Like or
   Unlike, Add to playlist, and Remove where the page is a place songs can be removed from. Songs a button cannot act on
   (a SoundCloud item has no like, an Apple Music song cannot join a local playlist, a song that cannot play cannot be queued)
   are left out of that button, and the button is disabled when none is left. Provider playlists are never written: Remove
   is offered on local playlists only, Liked songs and the PC library. Every removal has Undo. */
const plural = (n, one, many) => n + ' ' + (n === 1 ? one : many);

/* The selected songs in screen order, and which of them each button can act on. */
export function selectionInfo() {
 const ids = selectedIds(), off = new Set();
 for (const r of rows()) if (r.dataset.unavailable === 'true') off.add(r.dataset.song);
 return {
  ids,
  play: ids.filter(id => song(id) && !off.has(id)),
  like: ids.filter(likeableSong),
  pl: ids.filter(playlistableSong)
 };
}
/* What Remove means on this page, or null when it is not offered. */
export function removeKind() {
 if (route.name === 'playlist') { const p = Lib.playlists.get(route.id); return p && p.local ? 'playlist' : null; }
 if (route.name === 'liked') return 'liked';
 if (route.name === 'library' && route.source !== 'apple' && !isLocal()) return 'library';
 return null;
}
// The button says "Remove"; its title says from where.
const REMOVE_TITLE = {playlist: 'Remove from playlist', liked: 'Remove from Liked songs', library: 'Remove from library'};

/* ---------- The bar ---------- */
const btn = (key, label, ic, opts = {}) => '<button class="selbtn' + (opts.primary ? ' primary' : '') + '" data-sel="' + key + '" aria-label="' + (opts.title || label) + '" title="' + (opts.title || label) + '"' + (opts.off ? ' disabled' : '') + (opts.menu ? ' aria-haspopup="menu" aria-expanded="false"' : '') + '>' + (ic ? icon(ic, 2) : '') + '<span>' + label + '</span></button>';
let shown = 0;
export function drawBar() {
 const bar = $('#selbar'); if (!bar) return;
 const n = count();
 if (!n) {
  bar.hidden = true;
  if (shown) { bar.innerHTML = ''; shown = 0; }
  return;
 }
 const k = selectionInfo(), rm = removeKind();
 const allLiked = k.like.length > 0 && k.like.every(isLikedSong);
 const focused = document.activeElement && document.activeElement.dataset ? document.activeElement.dataset.sel : null;
 const text = countLabel(n);
 bar.innerHTML = '<div class="selpill"><span class="selcount" id="selcount">' + n + ' selected</span><div class="selacts" role="group" aria-labelledby="selcount">' +
  btn('play', 'Play', 'play', {primary: true, off: !k.play.length}) + btn('queue', 'Add to queue', 'queue', {off: !k.play.length}) +
  btn('like', allLiked ? 'Unlike' : 'Like', 'heart', {off: !k.like.length}) + btn('playlist', 'Add to playlist', 'plus', {off: !k.pl.length, menu: true}) +
  (rm ? btn('remove', 'Remove', 'x', {title: REMOVE_TITLE[rm]}) : '') +
  '<button class="iconbtn selx" data-sel="clear" aria-label="Clear selection" title="Clear selection (Esc)">' + icon('x', 2) + '</button></div></div>';
 bar.hidden = false;
 const wasShown = shown; shown = n;
 if (focused) { const again = bar.querySelector('[data-sel="' + focused + '"]'); if (again && !again.disabled) again.focus({preventScroll: true}); }
 // The bar slides up once when it first appears; later count changes only change its text.
 const pill = bar.firstChild;
 if (pill && pill.classList) { if (wasShown) pill.classList.add("in"); else requestAnimationFrame(() => pill.classList.add("in")); }
 announce(text);
}
function announce(text) { const a = $('#announce'); if (a) a.textContent = text; }

/* ---------- The actions ---------- */
export function playSelected() {
 const k = selectionInfo();
 if (!k.play.length) return;
 A.playList(k.play, 0, null);
}
export function queueSelected() {
 const k = selectionInfo();
 if (!k.play.length) return;
 A.addToQueue(k.play);
}
/* All liked: unlike them all; otherwise like the ones that are not. One toast with Undo that puts every like back as it was. */
export function likeSelected() {
 const k = selectionInfo();
 if (!k.like.length) return;
 const on = !k.like.every(isLikedSong), was = new Map(k.like.map(id => [id, isLikedSong(id)]));
 let changed = 0;
 for (const id of k.like) if (setLiked(id, on, {render: false})) changed++;
 if (route.name === 'liked') renderView({keepFocus: true});
 drawBar();
 const words = plural(changed || k.like.length, 'song', 'songs');
 toast((on ? 'Liked ' : 'Unliked ') + words, () => { for (const [id, w] of was) setLiked(id, w, {render: false}); if (route.name === 'liked') renderView({keepFocus: true}); drawBar(); });
}
export function addSelectedToPlaylist(plId) {
 const k = selectionInfo();
 if (!k.pl.length) return;
 const r = addSongsToPlaylist(plId, k.pl);
 if (!r) return;
 toast(addedText(r), r.added ? () => restorePlaylistSongs(plId, r.before) : undefined);
}
export function removeSelected() {
 const kind = removeKind(), ids = selectedIds();
 if (!kind || !ids.length) return false;
 const gone = new Set(ids);
 if (kind === 'playlist') {
  const p = store.playlists.find(x => x.id === route.id);
  if (!p) return false;
  const before = p.songIds.slice(), after = before.filter(id => !gone.has(id)), n = before.length - after.length;
  if (!n) return false;
  p.songIds = after; save(); loadLibrary(Lib.data);
  finishRemove();
  toast('Removed ' + plural(n, 'song', 'songs') + ' from ' + p.title, () => restorePlaylistSongs(p.id, before));
  return true;
 }
 if (kind === 'liked') {
  const was = ids.filter(isLikedSong);
  for (const id of was) setLiked(id, false, {render: false});
  finishRemove();
  toast('Removed ' + plural(was.length, 'song', 'songs') + ' from Liked songs', () => { for (const id of was) setLiked(id, true, {render: false}); renderView({keepFocus: true}); });
  return true;
 }
 if (kind === 'library') {
  const before = new Set(store.library), n = ids.filter(id => store.library.has(id)).length;
  for (const id of ids) store.library.delete(id);
  save();
  finishRemove();
  toast('Removed ' + plural(n, 'song', 'songs') + ' from your library', () => { store.library = before; save(); renderView({keepFocus: true}); });
  return true;
 }
 return false;
}
function finishRemove() {
 sel.ids = new Set(); sel.anchor = -1;
 renderPlaylists();
 renderView({keepFocus: true});
}
function playlistMenu(button) {
 const mine = [...Lib.playlists.values()].filter(p => p.local);
 const items = mine.map(p => ({id: 'pl:' + p.id, label: p.title}));
 if (items.length) items.push('-');
 items.push({id: 'new', label: 'New playlist'});
 openMenu(button, items, {title: 'Add to playlist', onPick: pick => {
  if (pick === 'new') { newPlaylist(selectionInfo().pl); return; }
  if (pick.startsWith('pl:')) addSelectedToPlaylist(pick.slice(3));
 }});
}

/* ---------- Keys ---------- */
const typingIn = t => !!t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));
/* Returns true when the key was a selection key and was handled. Called by the page's key handler once menus and dialogs
   have had their say. */
export function batchKeys(e) {
 const t = e.target;
 if (typingIn(t) || e.altKey) return false;
 const row = t && t.closest ? t.closest(ROW) : null;
 const mod = e.ctrlKey || e.metaKey;
 if (mod && !e.shiftKey && (e.key === 'a' || e.key === 'A')) {
  if (t && t.closest && t.closest('#np, #fs, #mini, #bar, dialog, #menu')) return false;
  if (selectEvery()) { e.preventDefault(); return true; }
  return false;
 }
 if (e.key === 'Escape' && count()) { e.preventDefault(); clearSel(); return true; }
 if (e.key === 'Delete' && count() && removeKind() && !mod) { if (removeSelected()) { e.preventDefault(); return true; } return false; }
 if (row && e.key === ' ' && !mod) { e.preventDefault(); selectRow(row, {ctrl: true}); return true; }
 if (row && e.shiftKey && !mod && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) { e.preventDefault(); extendFrom(row, e.key === 'ArrowDown' ? 1 : -1); return true; }
 return false;
}

export function initBatch() {
 initSelection();
 watchSelection(drawBar);
 const bar = $('#selbar');
 bar.addEventListener('click', e => {
  const b = e.target.closest('[data-sel]'); if (!b || b.disabled) return;
  switch (b.dataset.sel) {
   case 'play': playSelected(); break;
   case 'queue': queueSelected(); break;
   case 'like': likeSelected(); break;
   case 'playlist': if (b.getAttribute('aria-expanded') === 'true') break; playlistMenu(b); break;
   case 'remove': removeSelected(); break;
   case 'clear': clearSel(); break;
  }
 });
}
