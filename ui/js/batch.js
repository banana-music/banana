import {isSongPlayable} from './providers.js';
import {addSongsToPlaylist, addToPlaylistItem, addedText, drawHearts, likeableSong, newPlaylist, playlistChoices, playlistableSong, restorePlaylistSongs, setLiked} from './actions.js';
import {isHearted, likeAgain, sendLikes, sendUnlikes} from './appleFavorites.js';
import {applePlaylistItems, appleWritable, saveToAppleLibrary} from './appleLibraryWrites.js';
import {A, live} from './host.js';
import {rowElement} from './logic/rowWindow.js';
import {countLabel} from './logic/selection.js';
import {showsLikedLibrary} from './logic/appleLibrary.js';
import {route} from './router.js';
import {QUEUE_ROW, ROW, selectedEntries, selectedRows, clearSel, count, extendFrom, inSelection, initSelection, watchSelection, selectEvery, selectRow, selectedIds, sel} from './selection.js';
import {isMacPlatform} from './shortcuts.js';
import {Lib, isLikedSong, isLocal, loadLibrary, metaOf, save, song, store} from './state.js';
import {$} from './ui/dom.js';
import {icon} from './ui/icons.js';
import {openMenu} from './ui/menu.js';
import {toast} from './ui/toast.js';
import {renderView} from './views/index.js';
import {renderPlaylists} from './views/sidebar.js';

// Batch actions use the same like, playlist and playback commands as the row menus.
const plural = (n, one, many) => n + ' ' + (n === 1 ? one : many);

/* The selected songs in screen order, and which of them each button can act on. */
export function selectionInfo() {
 const picked = sel.queue ? selectedEntries() : selectedRows().map(row => ({
  song: row.dataset.song, unavailable: row.dataset.unavailable === 'true' || !!row.off || !!row.classList?.contains('off'),
  favorite: route.name === 'liked' && !showsLikedLibrary(route) && row.dataset.ai !== undefined
 }));
 const ids = picked.map(e => e.song);
 const playlist = !sel.queue && route.name === 'playlist' ? Lib.playlists.get(route.id) : null;
 const play = picked.filter(e => !e.unavailable && isSongPlayable(playlist, song(e.song)) && (!live || metaOf(e.song))).map(e => e.song);
 // A queue-only local id expires with this session. Apple and SoundCloud likes use a persistent id.
 // Apple Favorites shares the Liked songs page with local likes. Only the local rows are editable.
 const unique = new Set(picked.filter(e => !e.favorite).map(e => e.song));
 const stable = [...unique].filter(id => !song(id)?.transient || song(id)?.apple || song(id)?.sc);
 return {ids, play, like: stable.filter(likeableSong), pl: stable.filter(playlistableSong), apple: stable.filter(appleWritable)};
}
/* What Remove means on this page, or null when it is not offered. */
export function removeKind() {
 if (sel.queue) return 'queue';
 if (route.name === 'playlist') { const p = Lib.playlists.get(route.id); return p && p.local ? 'playlist' : null; }
 if (route.name === 'liked') return selectedRows().some(row => row.dataset.ai === undefined) ? 'liked' : null;
 if (route.name === 'library' && route.source !== 'apple' && route.source !== 'spotify' && !isLocal()) return 'library';
 return null;
}
// The button says "Remove"; its title says from where.
const REMOVE_TITLE = {queue: 'Remove from Up next', playlist: 'Remove from playlist', liked: 'Remove from Liked songs', library: 'Remove from library'};

/* ---------- The bar ---------- */
const btn = (key, label, ic, opts = {}) => '<button class="selbtn' + (opts.primary ? ' primary' : '') + '" data-sel="' + key + '" aria-label="' + (opts.title || label) + '" title="' + (opts.title || label) + '"' + (opts.off ? ' disabled' : '') + (opts.menu ? ' aria-haspopup="menu" aria-expanded="false"' : '') + '>' + (ic ? icon(ic, 2) : '') + '<span>' + label + '</span></button>';
let shown = 0;
export function drawBar() {
 const bar = $('#selbar'); if (!bar) return;
 const n = count();
 if (sel.queue && n) bar.removeAttribute('inert');
 if (!n) {
  if (shown) announce('Selection cleared');
  bar.hidden = true;
  if (shown) { bar.innerHTML = ''; shown = 0; }
  return;
 }
 const k = selectionInfo(), rm = removeKind();
 const allLiked = k.like.length > 0 && k.like.every(isHearted);
 const focused = document.activeElement && document.activeElement.dataset ? document.activeElement.dataset.sel : null;
 const text = countLabel(n) + (sel.queue ? ' in Up next' : '');
 const actionTitle = (label, eligible) => eligible && eligible < n ? label + ' (' + plural(eligible, 'song', 'songs') + ')' : label;
 const like = allLiked ? 'Unlike' : 'Like';
 const likeTitle = k.like.some(id => song(id)?.apple || song(id)?.sc) ? like + ' in Banana' : like;
 bar.innerHTML = '<div class="selpill"><span class="selcount" id="selcount">' + n + ' selected</span><div class="selacts" role="group" aria-labelledby="selcount">' +
  btn('play', 'Play', 'play', {primary: true, off: !k.play.length, title: actionTitle('Play', k.play.length)}) + btn('queue', 'Add to queue', 'queue', {off: !k.play.length, title: actionTitle('Add to queue', k.play.length)}) +
  btn('like', like, 'heart', {off: !k.like.length, title: actionTitle(likeTitle, k.like.length)}) + btn('playlist', 'Add to playlist', 'plus', {off: !k.pl.length && !k.apple.length, menu: true, title: actionTitle('Add to playlist', k.pl.length + k.apple.length)}) +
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
export function nextSelected() {
 const k = selectionInfo();
 if (!k.play.length) return;
 A.queueNext(k.play);
}
/* All liked: unlike them all; otherwise like the ones that are not. One toast with Undo that puts every like back as it was.
   Undo of a like changes Banana only: Banana does not know which songs were Apple Music favorites before the click, and must
   not remove those. */
export function likeSelected() {
 const k = selectionInfo();
 if (!k.like.length) return;
 const on = !k.like.every(isHearted), favoritesOnly = !on && !k.like.some(isLikedSong);
 const changed = k.like.filter(id => on ? !isHearted(id) && setLiked(id, true, {render: false}) : setLiked(id, false, {render: false}) || isHearted(id));
 // Apple's yes says nothing more, so this message keeps its Undo; a refusal has its own.
 const redraw = () => { if (route.name === 'liked') renderView({keepFocus: true}); drawHearts(); drawBar(); };
 const asked = on ? sendLikes(changed, {quiet: true}) > 0 : sendUnlikes(changed, {after: redraw, favoritesOnly});
 redraw();
 if (favoritesOnly && asked && !asked.left) return;
 if (favoritesOnly && !asked) { toast('Nothing was changed. Apple Music is still busy with your last likes.'); return; }
 const words = plural(changed.length || k.like.length, 'song', 'songs');
 toast((on ? 'Liked ' : 'Unliked ') + words + (asked ? '. Asking Apple Music too.' : ''), () => {
  if (!on) likeAgain(changed, asked);
  else {
   for (const id of changed) setLiked(id, false, {render: false});
   if (asked) toast('Unliked again in Banana. Songs that already went to Apple Music stay in your favorites there.');
  }
  redraw();
 });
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
 if (kind === 'queue') {
  const keys = selectedEntries().map(e => e.key);
  // Put keyboard focus back in the active queue before the bar disappears.
  const list = $('#fs:not([hidden]) .fs-uplist, #np:not([inert]) .uplist');
  const next = list?.querySelector('.uprow:not(.selected) .upbtn[data-key]');
  const drawer = list?.closest?.('#fsQueue');
  (next || (drawer ? drawer.querySelector('[data-act="fsQueue"]') : list && $('#npBtn')))?.focus();
  if (A.removeMany(keys) === false) return false;
  clearSel();
  return true;
 }
 if (kind === 'playlist') {
  const p = store.playlists.find(x => x.id === route.id);
  if (!p) return false;
  const slots = new Set();
  for (const {dataset} of selectedRows()) {
   const slot = Number(dataset.playlistIndex);
   if (p.songIds[slot] !== dataset.song) return false;
   slots.add(slot);
  }
  const before = p.songIds.slice(), after = before.filter((_, i) => !slots.has(i)), n = before.length - after.length;
  if (!n) return false;
  p.songIds = after; save(); loadLibrary(Lib.data);
  finishRemove();
  toast('Removed ' + plural(n, 'song', 'songs') + ' from ' + p.title, () => restorePlaylistSongs(p.id, before));
  return true;
 }
 if (kind === 'liked') {
  const was = selectionInfo().like.filter(isLikedSong);
  if (!was.length) return false;
  for (const id of was) setLiked(id, false, {render: false});
  const redraw = () => { if (route.name === 'liked') renderView({keepFocus: true}); };
  const asked = sendUnlikes(was, {after: redraw});
  finishRemove();
  toast('Removed ' + plural(was.length, 'song', 'songs') + ' from Liked songs' + (asked ? '. Asking Apple Music too.' : ''), () => { likeAgain(was, asked); redraw(); });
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
 clearSel();
 renderPlaylists();
 renderView({keepFocus: true});
}
/* What a pick from the playlist list does with the selected songs. */
function pickPlaylist(pick, apple) {
 if (pick === 'plNew') newPlaylist(selectionInfo().pl);
 else if (pick === 'appleSave') saveToAppleLibrary(selectionInfo().apple);
 else if (pick.startsWith('apl')) apple?.pick(pick, selectionInfo().apple);
 else if (pick.startsWith('pl:')) addSelectedToPlaylist(pick.slice(3));
}
export function playlistMenu(button) {
 const k = selectionInfo(), apple = k.apple.length ? applePlaylistItems() : null;
 openMenu(button, playlistChoices(k.pl, k.apple, apple).items, {title: 'Add to playlist', onPick: pick => pickPlaylist(pick, apple)});
}
/* The menu of several selected songs, for a right-click or More on one of them. False anywhere else. */
export function openSelectionMenu(el, at, {btn = null, returnTo = null} = {}) {
 if (!inSelection(el)) return false;
 const k = selectionInfo(), rm = removeKind(), items = [];
 // The same few words as on the bar when an action takes only some of the songs.
 const some = (label, n) => label + (n < count() ? ' (' + plural(n, 'song', 'songs') + ')' : '');
 const apple = k.apple.length ? applePlaylistItems() : null;
 if (k.play.length) items.push({id: 'next', label: some('Play next', k.play.length), icon: icon('next')}, {id: 'queue', label: some('Add to queue', k.play.length), icon: icon('queue')});
 if (k.pl.length || k.apple.length) items.push(addToPlaylistItem(k.pl, k.apple, apple));
 if (rm) {
  if (items.length) items.push('-');
  items.push({id: 'remove', label: rm === 'queue' ? 'Remove from queue' : rm === 'playlist' ? 'Remove from ' + Lib.playlists.get(route.id).title : REMOVE_TITLE[rm], icon: icon('minus')});
 }
 if (!items.length) return false;
 const opts = {title: plural(count(), 'song', 'songs'), returnTo: returnTo || btn, onPick: pick => {
  if (pick === 'next') nextSelected();
  else if (pick === 'queue') queueSelected();
  else if (pick === 'remove') removeSelected();
  else pickPlaylist(pick, apple);
 }};
 if (btn) openMenu(btn, items, {...opts, align: 'right'}); else openMenu(null, items, {...opts, at});
 return true;
}

/* ---------- A click on a button of a song, on a Mac ---------- */
/* WebKit there gives a clicked button no keyboard focus. The row around it gets that, and the button only when its menu closes.
   Space would select the song or press the button once more. It plays and pauses instead, until the keyboard moves on. */
let clicked = null; // {row, button}
const OVER_PAGE = '#menu, dialog'; // These give the keyboard back when they close.
function watchClicks() {
 document.addEventListener('mousedown', e => {
  if (e.target.closest?.(OVER_PAGE)) return;
  const button = e.button || e.ctrlKey || e.metaKey || e.shiftKey ? null : e.target.closest?.('button');
  const row = button?.closest(ROW);
  clicked = row ? {row, button} : null;
 }, true);
 document.addEventListener('focus', e => {
  const t = e.target;
  if (!clicked || t === clicked.row || t === clicked.button || t.closest?.(OVER_PAGE)) return;
  const row = t.closest?.(ROW);
  // The page was drawn again: the song has a new row.
  clicked = row && !clicked.row.isConnected && row.dataset.song === clicked.row.dataset.song ? {row, button: t} : null;
 }, true);
}

/* ---------- Keys ---------- */
const typingIn = t => !!t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));
/* Returns true when the key was a selection key and was handled. Called by the page's key handler once menus and dialogs
   have had their say. */
export function batchKeys(e) {
 const t = e.target;
 if (e.key === 'Tab') clicked = null;
 if (typingIn(t) || e.altKey) return false;
 const queueRow = t?.closest?.(QUEUE_ROW);
 const row = queueRow || t?.closest?.(ROW);
 const inBar = t?.closest?.('#selbar');
 const mod = e.ctrlKey || e.metaKey;
 if (mod && !e.shiftKey && (e.key === 'a' || e.key === 'A')) {
  const queue = !!(queueRow || t?.closest?.('#np .uplist, #fsQueue') || (inBar && sel.queue));
  if (!queue && t && t.closest && t.closest('#np, #fs, #mini, #bar, dialog, #menu')) return false;
  if (selectEvery(queue)) { e.preventDefault(); return true; }
  return false;
 }
 if (e.key === 'Escape' && count()) { e.preventDefault(); dismiss(); return true; }
 if (e.key === 'Tab' && !e.shiftKey && row && count() && !!queueRow === sel.queue) {
  const button = $('#selbar button:not(:disabled)');
  if (button) { e.preventDefault(); button.focus(); return true; }
 }
 // The delete key of a Mac is Backspace here. Its Delete is fn+delete.
 const remove = e.key === 'Delete' || (e.key === 'Backspace' && isMacPlatform());
 if (remove && !inBar && (!!queueRow !== sel.queue || (!row && t?.closest?.('#np, #fs, #mini, #bar')))) return false;
 if (remove && count() && removeKind() && !mod) { if (removeSelected()) { e.preventDefault(); return true; } return false; }
 // Shift+Space is the Ctrl+Space of a Mac, where macOS takes that one.
 const macSelect = e.key === ' ' && e.shiftKey && !mod && isMacPlatform();
 if (clicked && e.key === ' ' && !mod && !e.shiftKey && (t === clicked.row || t === clicked.button)) { e.preventDefault(); if (!e.repeat) A.toggle(); return true; }
 // Keep plain Space on a button for its native action.
 if (row && e.key === ' ' && (mod || macSelect || !t.closest?.('button, a'))) { e.preventDefault(); selectRow(row, {ctrl: true}); return true; }
 // With no song in focus it does nothing: it is no Space, which would pause, and it must not scroll.
 if (macSelect && !t?.closest?.('button')) { e.preventDefault(); return true; }
 if (row && e.shiftKey && !mod && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) { e.preventDefault(); extendFrom(row, e.key === 'ArrowDown' ? 1 : -1); return true; }
 return false;
}

function dismiss() {
 if (document.activeElement?.closest?.('#selbar')) {
  const row = sel.queue ? $('#fs:not([hidden]) .uprow.selected .upbtn, #np:not([inert]) .uprow.selected .upbtn') : rowElement(selectedRows()[0]);
  (row?.querySelector?.('.findNum') || row)?.focus();
 }
 clearSel();
}
export function initBatch() {
 if (isMacPlatform()) watchClicks();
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
   case 'clear': dismiss(); break;
  }
 });
}
