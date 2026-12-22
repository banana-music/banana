/* ---------- Changes in the listener's Apple Music library ----------
   Songs into an Apple playlist, a new Apple playlist, songs or an album saved to the library, and an album, a playlist or an
   artist as a favorite. Likes of songs are in appleFavorites.js. Each one is sent straight
   from a click and only once. The host tells what became of it. Apple documents no request that takes any of these back, so
   no message here offers Undo. After an answer that never came the host looks at the end of the playlist itself; the page
   never sends songs to a playlist again on its own, because they would be there twice. */

import {appleConnected} from './apple.js';
import {AB, SIDEBAR_VIEW, colOf, sideItems} from './browse/collections.js';
import {request, syncAppleSidebar} from './browse/requests.js';
import {hasOp, send} from './host.js';
import {WIRE, cleanFavorite, cleanRef, isCatalogId, sameRef} from './logic/appleWire.js';
import {plural} from './logic/util.js';
import {song} from './state.js';
import {$, esc} from './ui/dom.js';
import {icon} from './ui/icons.js';
import {openMenu} from './ui/menu.js';
import {toast} from './ui/toast.js';

/* Longer than the host needs with other changes in front of this one. */
export const WRITE_TIMEOUT_MS = 90000;
/* The most songs one change names, as in the host. */
export const WRITE_SONGS = 100;
export const PLAYLIST_NAME_MAX = 100;
/* Apple takes a moment before a change shows in what it returns. */
export const REREAD_MS = 1500;

/* Changes waiting for their answer, by request id: {gen, timer, done}. */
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

/* `all` gives `done` every result, also the ones that have a shared line. */
function ask(payload, done, {all = false} = {}) {
 let id = null;
 try { id = appleLibraryOn() ? send(WIRE.in.libraryWrite, payload) : null; } catch { id = null; }
 if (!Number.isSafeInteger(id) || id < 0) { toast(SHARED_LINES.appleUnavailable); return false; }
 WRITES.set(id, {gen: AB.gen, done, all, timer: setTimeout(() => finish(id, 'unconfirmed'), WRITE_TIMEOUT_MS)});
 return true;
}
function finish(id, result) {
 const w = WRITES.get(id);
 if (!w) return;
 clearTimeout(w.timer);
 WRITES.delete(id);
 if (SHARED_LINES[result] && !w.all) toast(SHARED_LINES[result]);
 else w.done(result, w.gen === AB.gen);
}
export function onAppleLibraryWrite(p) {
 const m = cleanFavorite(p);
 if (m) finish(m.request, m.result);
}
export function resetWrites() {
 for (const w of WRITES.values()) clearTimeout(w.timer);
 WRITES.clear();
}

/* Reads lists the page already shows again, once Apple has had a moment. */
function rereadLater(find) {
 const gen = AB.gen;
 setTimeout(() => {
  if (AB.gen !== gen || !appleConnected()) return;
  for (const e of find()) if (e && e.state === 'done' && e.reqId === null) request(e, 'refresh');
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
/* A catalog album or playlist goes by the reference of its card. */
export function favoriteOnApple(ref, title) {
 const item = cleanRef(ref);
 return !!item && favorite({action: 'favorite', item}, title);
}
/* Follow on an Apple artist's page is a switch in Banana. Turning it on also asks Apple Music for a favorite, and whatever
   Apple answers, the switch stays as the listener set it. Turning it off stays in Banana, because Apple documents no request
   that takes a favorite back. `key` is the switch's own id (views/appleArtist.js). */
const FOLLOW_KEY = 'apple.artist.';
export function followOnApple(key, name, on) {
 const artist = typeof key === 'string' && key.startsWith(FOLLOW_KEY) ? key.slice(FOLLOW_KEY.length) : '';
 if (!isCatalogId(artist) || !appleLibraryOn()) return false;
 const who = name || 'this artist';
 if (on) return favorite({action: 'favoriteArtist', artist}, who, ' You still follow ' + who + ' in Banana.');
 toast('You no longer follow ' + who + ' in Banana. Your Apple Music favorites stay as they are.');
 return false;
}
function favorite(payload, what, kept = '') {
 const sent = ask(payload, (result, current) => {
  if (result === 'added') { toast('Added ' + what + ' to your Apple Music favorites'); return; }
  if (SHARED_LINES[result]) { toast(SHARED_LINES[result] + kept); return; }
  if (result === 'refused') { toast('Apple Music did not accept ' + what + ' as a favorite.' + kept); return; }
  // Asking for the same favorite twice changes nothing on Apple Music, so trying again is safe.
  tryAgain('Apple Music did not confirm ' + what + ' as a favorite.' + kept, current, () => favorite(payload, what, kept));
 }, {all: true});
 if (sent) toast('Adding ' + what + ' to your Apple Music favorites…');
 return sent;
}
/* Offered only in the account the click was meant for. */
function tryAgain(text, current, run) {
 const gen = AB.gen;
 if (current) toast(text, () => { if (AB.gen === gen) run(); else toast('Nothing was sent, because the connection to Apple Music changed.'); }, undefined, 'Try again');
 else toast(text);
}

/* ---------- Choosing a playlist ---------- */
/* The menu items for the account's playlists, and what a pick of one does. The ids are places in this list, taken when the
   menu opens, so a refresh while it is open cannot turn a pick into another playlist. */
export function applePlaylistItems() {
 const cards = editableApplePlaylists();
 const items = cards.map((c, i) => ({id: 'apl:' + i, label: c.title, icon: icon('playlist')}));
 items.push({id: 'aplNew', label: 'New Apple Music playlist', icon: icon('plus')});
 const pick = (id, songs) => {
  if (id === 'aplNew') return openNewApplePlaylist(songs);
  const card = id.startsWith('apl:') ? cards[Number(id.slice(4))] : null;
  return card ? addToApplePlaylist(card, songs) : false;
 };
 return {items, pick};
}
export function openApplePlaylistMenu(ids, {btn = null, at = null, returnTo = null} = {}) {
 const {items, pick} = applePlaylistItems();
 const opts = {title: 'Add to Apple Music playlist', onPick: id => pick(id, ids)};
 if (btn) openMenu(btn, items, {...opts, align: 'right', returnTo: returnTo || btn});
 else openMenu(null, items, {...opts, at, returnTo});
 return true;
}

/* ---------- A new playlist ----------
   Apple documents no request that renames a playlist, so the name is asked for first. */
let forSongs = [];
export function openNewApplePlaylist(ids = []) {
 const d = $('#applePl');
 if (!d || (ids.length && !songsFor(ids))) return false;
 forSongs = ids.slice();
 const n = forSongs.length;
 d.innerHTML = '<div class="prompt"><h2 id="applePlTitle">New Apple Music playlist</h2>' +
  '<p>' + (n ? 'Banana makes it in your Apple Music library with ' + esc(songWords(n)) + '.' : 'Banana makes it in your Apple Music library.') + ' To rename or delete it later, use Apple Music.</p>' +
  '<label class="plfield" for="applePlName"><span>Name</span><input id="applePlName" type="text" maxlength="' + PLAYLIST_NAME_MAX + '" autocomplete="off" spellcheck="false"></label>' +
  '<div class="acts"><button type="button" class="btn primary" data-act="applePlCreate">Create</button><button type="button" class="btn ghost" data-act="applePlCancel">Cancel</button></div></div>';
 if (!d.open && typeof d.showModal === 'function') d.showModal();
 $('#applePlName')?.focus();
 return true;
}
export function closeNewApplePlaylist() {
 const d = $('#applePl');
 if (d && d.open && typeof d.close === 'function') d.close();
}
export function createApplePlaylist() {
 const field = $('#applePlName');
 const name = String(field?.value || '').replace(/[\u0000-\u001f\u007f-\u009f]+/g, ' ').trim();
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
  if (e.key === 'Enter' && !e.isComposing && e.target && e.target.id === 'applePlName') { e.preventDefault(); createApplePlaylist(); }
 });
}
