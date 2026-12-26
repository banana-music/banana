/* ---------- Changes in the listener's Apple Music library ----------
   Songs into and out of an Apple playlist, a new, renamed or deleted Apple playlist, songs or an album saved to the library, and an album, a playlist or an
   artist as a favorite or no longer one. Likes of songs are in appleFavorites.js. Each one is sent straight
   from a click and only once. The host tells what became of it. Only a favorite can be taken back, so no other message here
   offers Undo. After an answer that never came the host looks at the end of the playlist itself; the page
   never sends songs to a playlist again on its own, because they would be there twice. */

import {appleConnected} from './apple.js';
import {likeSession} from './appleFavorites.js';
import {AB, SIDEBAR_VIEW, colOf, sideItems} from './browse/collections.js';
import {request, syncAppleSidebar} from './browse/requests.js';
import {hasOp, send} from './host.js';
import {go, route} from './router.js';
import {appleRowId, sidebarAppleRows} from './logic/appleLibrary.js';
import {ARTIST_LINES} from './logic/appleText.js';
import {WIRE, cleanFavorite, cleanRef, isCatalogId, refKey, sameRef} from './logic/appleWire.js';
import {plural} from './logic/util.js';
import {save as saveStore, song, store} from './state.js';
import {playlistArt} from './ui/art.js';
import {$, $$, esc} from './ui/dom.js';
import {icon} from './ui/icons.js';
import {toast} from './ui/toast.js';
import {renderView} from './views/index.js';

/* Longer than the host needs with other changes in front of this one. */
export const WRITE_TIMEOUT_MS = 90000;
/* The most songs one change names, as in the host. */
export const WRITE_SONGS = 100;
export const PLAYLIST_NAME_MAX = 100;
/* Apple takes a moment before a change shows in what it returns. */
export const REREAD_MS = 1500;

/* Changes waiting for their answer, by request id: {session, timer, done}. The session changes with every lost connection and
   every account, so an old message cannot send anything to another account. */
export const WRITES = new Map();

export const appleLibraryOn = () => appleConnected() && hasOp(WIRE.in.libraryWrite);
const catalogOf = id => { const s = song(id); return s && s.apple && s.identity && typeof s.identity.catalog === 'string' ? s.identity.catalog : null; };
/* A song Apple Music can take: one from its catalog, while an account is connected. */
export const appleWritable = id => appleLibraryOn() && catalogOf(id) !== null;
const isEditable = it => it.kind === 'card' && it.ref.kind === 'playlist' && it.ref.namespace === 'library' && it.canAdd === true;
/* The account's playlists that Apple says the listener may change, as the sidebar holds them. */
export function editableApplePlaylists() {
 const e = appleLibraryOn() ? colOf(SIDEBAR_VIEW) : null;
 return e ? sideItems(e).filter(isEditable) : [];
}

const SHARED_LINES = {
 appleBusy: 'Apple Music is busy, so nothing was changed. Try again in a moment.',
 appleUnavailable: 'Apple Music isn\'t connected, so nothing was changed.',
 notListed: 'This list is out of date. Open it again, then try once more.'
};

const ACCOUNT_CHANGED = 'Nothing was sent, because the connection to Apple Music changed.';

/* `all` gives `done` every result, also the ones that have a shared line. */
export function ask(payload, done, {all = false} = {}) {
 let id = null;
 try { id = appleLibraryOn() ? send(WIRE.in.libraryWrite, payload) : null; } catch { id = null; }
 if (!Number.isSafeInteger(id) || id < 0) { toast(SHARED_LINES.appleUnavailable); return false; }
 WRITES.set(id, {session: likeSession(), done, all, timer: setTimeout(() => finish(id, 'unconfirmed'), WRITE_TIMEOUT_MS)});
 return true;
}
function finish(id, result) {
 const w = WRITES.get(id);
 if (!w) return;
 clearTimeout(w.timer);
 WRITES.delete(id);
 if (SHARED_LINES[result] && !w.all) toast(SHARED_LINES[result]);
 else w.done(result, w.session === likeSession());
}
export function onAppleLibraryWrite(p) {
 const m = cleanFavorite(p);
 if (m) finish(m.request, m.result);
}
export function resetWrites() {
 for (const w of WRITES.values()) clearTimeout(w.timer);
 WRITES.clear();
}

/* Reads lists the page already shows again, once Apple has had a moment. A list that is just loading another page waits its
   turn, a few times at most. */
export function rereadLater(find, tries = 5) {
 const gen = AB.gen;
 setTimeout(() => {
  if (AB.gen !== gen || !appleConnected()) return;
  const busy = new Set();
  for (const e of find()) {
   if (!e || e.state !== 'done') continue;
   if (e.reqId === null) request(e, 'refresh'); else busy.add(e.key);
  }
  if (busy.size && tries > 1) rereadLater(() => find().filter(e => e && busy.has(e.key)), tries - 1);
 }, REREAD_MS);
}

/* The catalog ids of the songs Apple Music can take, or null with a message when there are none or too many. */
function songsFor(ids) {
 const songs = ids.map(catalogOf).filter(Boolean);
 if (!songs.length) return null;
 if (songs.length > WRITE_SONGS) { toast('Choose up to ' + WRITE_SONGS + ' Apple Music songs at a time.'); return null; }
 return songs;
}
const songWords = n => plural(n, 'song', 'songs');

export function addToApplePlaylist(card, ids) {
 const ref = cleanRef(card && card.ref), songs = songsFor(ids);
 if (!ref || !songs) return false;
 const title = card.title, n = songs.length;
 const sent = ask({action: 'addToPlaylist', playlist: ref, songs}, (result, current) => {
  if (result === 'refused') { toast('Apple Music did not accept the change to ' + title + '. Nothing was added.'); return; }
  if (result === 'added') {
   toast('Added ' + songWords(n) + ' to ' + title + ' on Apple Music');
   const e = current ? colOf(SIDEBAR_VIEW) : null;
   const live = e ? sideItems(e).find(it => it.kind === 'card' && sameRef(it.ref, ref)) : null;
   if (live && live.trackCount != null) { live.trackCount += n; syncAppleSidebar(); }
  } else if (result === 'atEnd') toast('Apple Music did not confirm the change, but ' + title + ' ends with ' + (n === 1 ? 'this song.' : 'these songs.'));
  else toast('Apple Music did not confirm the change. Look at ' + title + ' before you add again, so no song is there twice.');
  if (current) rereadLater(() => [colOf('playlistTracks', ref)]);
 });
 if (sent) toast('Adding ' + songWords(n) + ' to ' + title + ' on Apple Music…');
 return sent;
}

export function saveToAppleLibrary(ids) {
 const songs = songsFor(ids);
 return !!songs && save({action: 'saveSongs', songs}, songWords(songs.length), 'librarySongs');
}
export function saveAppleAlbum(ref, title) {
 const album = cleanRef(ref);
 return !!album && save({action: 'saveAlbum', album}, title, 'libraryAlbums');
}
function save(payload, what, view) {
 const sent = ask(payload, (result, current) => {
  if (result === 'refused') { toast('Apple Music did not accept this. Nothing was saved.'); return; }
  if (result === 'added') toast('Saved ' + what + ' to your Apple Music library');
  // Saving something twice changes nothing on Apple Music, so trying again is safe. Only in the account it was meant for.
  else tryAgain('Apple Music did not confirm that ' + what + ' was saved.', current, () => save(payload, what, view));
  if (current) rereadLater(() => [colOf(view)]);
 });
 if (sent) toast('Saving ' + what + ' to your Apple Music library…');
 return sent;
}

/* ---------- Favorites other than songs ---------- */
/* The albums and playlists Apple Music took as favorites from here, by reference, for this connection only. Banana does not read
   from Apple which ones are favorites, so it offers to remove only these. */
const KNOWN = {session: null, refs: new Set()};
const known = () => { const now = likeSession(); if (KNOWN.session !== now) { KNOWN.session = now; KNOWN.refs.clear(); } return KNOWN.refs; };
export const isAppleFavoriteItem = ref => known().has(refKey(ref));
/* A catalog album or playlist goes by the reference of its card. */
export function favoriteOnApple(ref, title) {
 const item = cleanRef(ref);
 return !!item && favorite({action: 'favorite', item}, title, {then: () => known().add(refKey(item))});
}
export function unfavoriteOnApple(ref, title) {
 const item = cleanRef(ref);
 return !!item && isAppleFavoriteItem(item) && unfavorite({action: 'unfavorite', item}, title, {
  then: () => known().delete(refKey(item)), undo: current => { if (current) favoriteOnApple(item, title); else toast(ACCOUNT_CHANGED); }
 });
}
/* The menu item that fits what Banana knows of this album or playlist, and what a pick of it does. */
export const appleFavoriteItem = ref => isAppleFavoriteItem(ref)
 ? {id: 'appleUnfav', label: 'Remove from Apple Music favorites', icon: icon('heart').replace('fill="none"', 'fill="currentColor"')}
 : {id: 'appleFav', label: 'Add to Apple Music favorites', icon: icon('heart')};
/* Follow on an Apple artist's page is a switch in Banana. A click on it also asks Apple Music to add or remove the favorite,
   and whatever Apple answers, the switch stays as the listener set it. `key` is the switch's own id (views/appleArtist.js). */
const FOLLOW_KEY = 'apple.artist.';
export function followOnApple(key, name, on) {
 const artist = typeof key === 'string' && key.startsWith(FOLLOW_KEY) ? key.slice(FOLLOW_KEY.length) : '';
 if (!isCatalogId(artist) || !appleLibraryOn()) return false;
 const who = name || 'this artist';
 if (on) return favorite({action: 'favoriteArtist', artist}, who, {kept: ' You still follow ' + who + ' in Banana.', still: () => store.follows.has(key)});
 return unfavorite({action: 'unfavoriteArtist', artist}, who, {
  kept: ' You no longer follow ' + who + ' in Banana.',
  still: () => !store.follows.has(key),
  undo: current => { setFollow(key, true); if (current) followOnApple(key, name, true); }
 });
}
/* Sets the switch and every Follow button on the page that shows it. */
export function setFollow(key, on) {
 if (on) store.follows.add(key); else store.follows.delete(key);
 saveStore();
 for (const b of $$('[data-act="follow"][data-id="' + CSS.escape(key) + '"]')) { b.setAttribute('aria-pressed', String(on)); b.textContent = on ? ARTIST_LINES.following : ARTIST_LINES.follow; }
}
/* `then` runs when Apple did it. `still` says whether the listener still wants it when the answer comes: after another click on
   Follow, that click has its own message. */
function favorite(payload, what, {kept = '', then = null, still = () => true} = {}) {
 const sent = ask(payload, (result, current) => {
  if (result === 'added' && current) then?.();
  if (!still()) return;
  if (result === 'added') { toast('Added ' + what + ' to your Apple Music favorites'); return; }
  if (SHARED_LINES[result]) { toast(SHARED_LINES[result] + kept); return; }
  if (result === 'refused') { toast('Apple Music did not accept ' + what + ' as a favorite.' + kept); return; }
  // Asking for the same favorite twice changes nothing on Apple Music, so trying again is safe.
  tryAgain('Apple Music did not confirm ' + what + ' as a favorite.' + kept, current, () => { if (still()) favorite(payload, what, {kept, then, still}); });
 }, {all: true});
 if (sent) toast('Adding ' + what + ' to your Apple Music favorites…');
 return sent;
}
/* Apple does not document this request; its own web player sends it. `undo` gets whether the account is the same. */
function unfavorite(payload, what, {kept = '', then = null, undo, still = () => true}) {
 const session = likeSession();
 const sent = ask(payload, (result, current) => {
  if (result === 'removed' && current) then?.();
  if (!still()) return;
  if (result === 'removed') {
   const text = 'Removed ' + what + ' from your Apple Music favorites.' + kept;
   if (current) toast(text, () => { if (still()) undo(session === likeSession()); }); else toast(text);
  } else if (result === 'refused') toast('Apple Music did not accept the change, so your favorites there stay as they are.' + kept);
  else if (SHARED_LINES[result]) toast(SHARED_LINES[result] + kept);
  else tryAgain('Apple Music did not confirm that ' + what + ' was removed from your favorites.' + kept, current, () => { if (still()) unfavorite(payload, what, {kept, then, undo, still}); });
 }, {all: true});
 if (sent) toast('Removing ' + what + ' from your Apple Music favorites…');
 return sent;
}
/* Offered only in the account the click was meant for. */
function tryAgain(text, current, run) {
 const session = likeSession();
 if (current) toast(text, () => { if (session === likeSession()) run(); else toast(ACCOUNT_CHANGED); }, undefined, 'Try again');
 else toast(text);
}

/* ---------- Editing a playlist ----------
   The order of a playlist is in appleReorder.js. Apple documents none of these three requests; its own web player sends them. None has Undo: Apple puts a song back only at
   the end, and a deleted playlist does not come back. After an unclear answer the lists are read again and nothing is sent a
   second time. */
export const liveCard = ref => {
 const e = appleLibraryOn() && ref ? colOf(SIDEBAR_VIEW) : null;
 return e ? sideItems(e).find(it => it.kind === 'card' && sameRef(it.ref, ref)) || null : null;
};
/* What the listener may do to this playlist, as Apple marked its card. */
export function applePlaylistRights(ref) {
 const card = liveCard(ref);
 return {edit: !!card && isEditable(card), remove: !!card && card.canDelete === true};
}
const sameSong = (a, b) => !!a && !!b && (a.catalog !== undefined ? a.catalog === b.catalog : a.libraryUpload !== undefined && a.libraryUpload === b.libraryUpload);
/* `row` is {entry, item} of a song row on the playlist's own page. */
export const appleRowRemovable = row => !!row && !!row.entry && !!row.item && row.item.kind === 'song' && row.entry.view === 'playlistTracks' && applePlaylistRights(row.entry.detail).edit;
export function removeFromApplePlaylist(row) {
 if (!appleRowRemovable(row)) return false;
 const {entry, item} = row, list = liveCard(entry.detail).title, title = item.track.title;
 const copies = entry.items.filter(it => it.kind === 'song' && sameSong(it.track.identity, item.track.identity)).length;
 const run = () => sendRemoval(entry, item, list, title);
 // Apple takes out every copy at once, so more than one, or a list with songs not loaded yet, is asked about first.
 if (copies < 2 && entry.cursor === null) return run();
 return openPrompt({
  title: 'Remove every copy?', action: 'Remove', run,
  text: (copies > 1 ? title + ' is in ' + list + ' ' + copies + ' times' + (entry.cursor === null ? '. ' : ' or more. ') : 'Banana has not loaded all of ' + list + ', so ' + title + ' may be in it more than once. ') + 'Apple Music removes every copy.'
 });
}
function sendRemoval(entry, item, list, title) {
 const ref = entry.detail;
 const sent = ask({action: 'removeFromPlaylist', playlist: ref, row: item.key}, (result, current) => {
  if (result === 'refused') { toast('Apple Music did not accept the change to ' + list + '. Nothing was removed.'); return; }
  if (result !== 'removed') {
   toast('Apple Music did not confirm the change. Look at ' + list + ' to see whether ' + title + ' is still there.');
   if (current) rereadLater(() => [colOf('playlistTracks', ref), colOf(SIDEBAR_VIEW)]);
   return;
  }
  toast('Removed ' + title + ' from ' + list + ' on Apple Music');
  if (!current) return;
  const live = colOf('playlistTracks', ref), card = liveCard(ref);
  const before = live ? live.items.length : 0;
  if (live) live.items = live.items.filter(it => it.kind !== 'song' || !sameSong(it.track.identity, item.track.identity));
  const gone = live ? before - live.items.length : 1;
  if (card && card.trackCount != null) { card.trackCount = Math.max(0, card.trackCount - gone); syncAppleSidebar(); }
  if (live && route.name === 'appleList' && route.id === live.key) renderView({keepFocus: true});
  // The songs behind the loaded ones moved up, so Load more would skip some. And rows that look like one song can be two
  // different ones in the library, of which Apple removed only one.
  if (live && (live.cursor !== null || gone > 1)) rereadLater(() => [colOf('playlistTracks', ref)]);
 });
 if (sent) toast('Removing ' + title + ' from ' + list + ' on Apple Music…');
 return sent;
}
export function openAppleRename(ref) {
 const card = applePlaylistRights(ref).edit ? liveCard(ref) : null;
 return !!card && openPrompt({title: 'Rename playlist', action: 'Rename', name: card.title, run: name => {
  if (name === card.title) return false;
  const was = card.title;
  const sent = ask({action: 'renamePlaylist', playlist: ref, name}, (result, current) => {
   if (result === 'refused') { toast('Apple Music did not accept the new name. The playlist is still called ' + was + '.'); return; }
   if (result !== 'renamed') {
    toast('Apple Music did not confirm the new name for ' + was + '.');
    if (current) rereadLater(() => [colOf(SIDEBAR_VIEW)]);
    return;
   }
   toast('Renamed ' + was + ' to ' + name + ' on Apple Music');
   const live = current ? liveCard(ref) : null;
   if (!live) return;
   live.title = name;
   syncAppleSidebar();
   if (route.name === 'appleList' && sameRef(route.ref, ref)) { route.title = name; renderView({keepFocus: true}); }
  });
  if (sent) toast('Renaming ' + was + ' on Apple Music…');
  return sent;
 }});
}
export function openAppleDelete(ref) {
 const card = applePlaylistRights(ref).remove ? liveCard(ref) : null;
 if (!card) return false;
 const title = card.title;
 return openPrompt({title: 'Delete ' + title + '?', text: 'This deletes the playlist from your Apple Music library on all your devices. It can\'t be undone.', action: 'Delete', run: () => {
  const sent = ask({action: 'deletePlaylist', playlist: ref}, (result, current) => {
   if (result === 'refused') { toast('Apple Music did not accept this. ' + title + ' was not deleted.'); return; }
   if (result !== 'removed') {
    toast('Apple Music did not confirm that ' + title + ' was deleted. Look for it in your playlists.');
    if (current) rereadLater(() => [colOf(SIDEBAR_VIEW)]);
    return;
   }
   toast('Deleted ' + title + ' from your Apple Music library');
   const e = current ? colOf(SIDEBAR_VIEW) : null;
   if (!e) return;
   e.items = e.items.filter(it => !sameRef(it.ref, ref));
   AB.sideLast = AB.sideLast.filter(it => !sameRef(it.ref, ref));
   syncAppleSidebar();
   if (route.name === 'appleList' && sameRef(route.ref, ref)) go({name: 'library'});
  });
  if (sent) toast('Deleting ' + title + ' from your Apple Music library…');
  return sent;
 }});
}
/* One question in the Apple playlist dialog: a name to type, or a choice whose safe answer has the focus. The answer counts
   only while the same account is connected. */
let prompt = null;
function openPrompt({title, text = '', action, run, name = null}) {
 const d = $('#applePl');
 if (!d) return false;
 prompt = {run, named: name !== null, session: likeSession()};
 d.innerHTML = '<div class="prompt"><h2 id="applePlTitle">' + esc(title) + '</h2>' + (text ? '<p>' + esc(text) + '</p>' : '') +
  (name !== null ? '<label class="plfield" for="applePlName"><span>Name</span><input id="applePlName" type="text" maxlength="' + PLAYLIST_NAME_MAX + '" value="' + esc(name) + '" autocomplete="off" spellcheck="false"></label>' : '') +
  '<div class="acts"><button type="button" class="btn primary" data-act="applePlOk">' + esc(action) + '</button><button type="button" class="btn ghost" data-act="applePlCancel">Cancel</button></div></div>';
 if (!d.open && typeof d.showModal === 'function') d.showModal();
 const first = $(name !== null ? '#applePlName' : '#applePl [data-act="applePlCancel"]');
 first?.focus();
 if (name !== null) first?.select?.();
 return true;
}
const typedName = field => String(field?.value || '').replace(/[\u0000-\u001f\u007f-\u009f]+/g, ' ').trim();
export function confirmApplePrompt() {
 const p = prompt;
 if (!p) return false;
 const field = p.named ? $('#applePlName') : null, name = p.named ? typedName(field) : null;
 if (p.named && !name) { field?.setAttribute('aria-invalid', 'true'); field?.focus(); return false; }
 closeNewApplePlaylist();
 if (p.session !== likeSession()) { toast(ACCOUNT_CHANGED); return false; }
 return p.run(name);
}

/* ---------- Choosing a playlist ---------- */
/* The menu items for the account's playlists, and what a pick of one does. The ids are places in this list, taken when the
   menu opens, so a refresh while it is open cannot turn a pick into another playlist. */
export function applePlaylistItems() {
 const cards = editableApplePlaylists();
 const rows = new Map(sidebarAppleRows(cards).map(r => [r.id, r]));
 const items = [{id: 'aplNew', label: 'New Apple Music playlist', icon: icon('plus')}, ...cards.map((c, i) => ({id: 'apl:' + i, label: c.title, icon: playlistArt(rows.get(appleRowId(c.ref)) || {})}))];
 const pick = (id, songs) => {
  if (id === 'aplNew') return openNewApplePlaylist(songs);
  const card = id.startsWith('apl:') ? cards[Number(id.slice(4))] : null;
  return card ? addToApplePlaylist(card, songs) : false;
 };
 // Banana knows what is in an Apple playlist only once it has read that playlist's songs.
 const holds = (id, ids) => {
  const card = id.startsWith('apl:') ? cards[Number(id.slice(4))] : null, read = card && colOf('playlistTracks', card.ref);
  if (!read) return false;
  const have = new Set(read.items.filter(it => it.kind === 'song').map(it => it.track.identity.catalog));
  return ids.every(song => have.has(catalogOf(song)));
 };
 return {items, pick, holds};
}

/* ---------- A new playlist ----------
   The name is asked for first, so no playlist is made that nobody named. */
let forSongs = [];
export function openNewApplePlaylist(ids = []) {
 const d = $('#applePl');
 if (!d || (ids.length && !songsFor(ids))) return false;
 prompt = null;
 forSongs = ids.slice();
 d.innerHTML = '<div class="prompt"><h2 id="applePlTitle">New Apple Music playlist</h2>' +
  '<label class="plfield" for="applePlName"><span>Name</span><input id="applePlName" type="text" maxlength="' + PLAYLIST_NAME_MAX + '" autocomplete="off" spellcheck="false"></label>' +
  '<div class="acts"><button type="button" class="btn primary" data-act="applePlCreate">Create</button><button type="button" class="btn ghost" data-act="applePlCancel">Cancel</button></div></div>';
 if (!d.open && typeof d.showModal === 'function') d.showModal();
 $('#applePlName')?.focus();
 return true;
}
export function closeNewApplePlaylist() {
 prompt = null;
 const d = $('#applePl');
 if (d && d.open && typeof d.close === 'function') d.close();
}
export function createApplePlaylist() {
 const field = $('#applePlName');
 const name = typedName(field);
 if (!name) { field?.setAttribute('aria-invalid', 'true'); field?.focus(); return false; }
 const songs = forSongs.length ? songsFor(forSongs) : [];
 closeNewApplePlaylist();
 if (!songs) return false;
 const sent = ask({action: 'newPlaylist', name, songs}, (result, current) => {
  if (result === 'refused') { toast('Apple Music did not accept the new playlist. Nothing was made.'); return; }
  toast(result === 'added' ? 'Created ' + name + ' on Apple Music' + (songs.length ? ' with ' + songWords(songs.length) : '')
   : 'Apple Music did not confirm the new playlist. Look for ' + name + ' before you make it again.');
  if (current) rereadLater(() => [colOf(SIDEBAR_VIEW)]);
 });
 if (sent) toast('Creating ' + name + ' on Apple Music…');
 return sent;
}
const dialog = $('#applePl');
if (dialog && typeof dialog.addEventListener === 'function') {
 dialog.addEventListener('keydown', e => {
  if (e.key === 'Enter' && !e.isComposing && e.target && e.target.id === 'applePlName') { e.preventDefault(); if (prompt) confirmApplePrompt(); else createApplePlaylist(); }
 });
}
