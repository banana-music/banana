import {A} from './host.js';
import {fallbackCover} from './logic/color.js';
import {go, route} from './router.js';
import {Lib, curSong, isLikedSong, isLocal, loadLibrary, nextAppleLikeAt, save, song, store, trimAppleLikes} from './state.js';
import {$, $$} from './ui/dom.js';
import {popHeart} from './ui/heart.js';
import {appleCredits} from './ui/links.js';
import {icon} from './ui/icons.js';
import {openMenu} from './ui/menu.js';
import {toast} from './ui/toast.js';
import {copySongField, openSongInfo, shareSong, songInfo} from './songInfo.js';
import {renderView} from './views/index.js';
import {renderPlaylists} from './views/sidebar.js';

/* ---------- Row context menus for songs ----------
   Shared by the table, card and artist-row context menus and reusable by a future search redesign. Every item is a real
   action: missing album or artist metadata leaves its navigation item out, an unavailable row keeps only the items that
   do work, and a SoundCloud transient item keeps only Song info, copy and share (no play, like or library writes). */
const localPlaylists = () => [...Lib.playlists.values()].filter(p => p.local);
const addBlock = (items, block) => { if (!block.length) return; if (items.length) items.push('-'); items.push(...block); };
export function songMenuItems(id, opts = {}) {
 const s = song(id);
 if (!s) return [];
 const playable = opts.playable !== false;
 const apple = !!s.apple;
 const catalog = apple && s.identity && typeof s.identity.catalog === 'string' ? s.identity.catalog : null;
 const items = [];
 if (!s.sc) {
  if (playable) items.push({id: 'play', label: 'Play now', icon: icon('play')}, {id: 'next', label: 'Play next', icon: icon('next')}, {id: 'queue', label: 'Add to queue', icon: icon('queue')});
  // Apple Music has no rating write here. A catalog Apple song can still be liked in Banana on this PC; an upload or
  // unresolved Apple row is left without a like item rather than storing a transient id.
  if (!apple || catalog) {
   const liked = isLikedSong(id);
   items.push({id: 'like', label: liked ? 'Unlike song' : 'Like song', icon: liked ? icon('heart').replace('fill="none"', 'fill="currentColor"') : icon('heart')});
  }
  if (!apple && !isLocal()) {
   const inLib = store.library.has(id);
   items.push({id: 'lib', label: inLib ? 'Remove from library' : 'Add to library', icon: icon(inLib ? 'minus' : 'plus')});
  }
  const mine = apple ? [] : localPlaylists();
  if (mine.length) {
   items.push('-');
   for (const p of mine) items.push({id: 'pl:' + p.id, label: 'Add to ' + p.title, icon: icon('playlist')});
  }
  const nav = [];
  if (s.albumId) nav.push({id: 'album', label: 'Go to album', icon: icon('album')});
  if (s.artistId || (apple && appleCredits(s).length > 0)) nav.push({id: 'artist', label: 'Go to artist', icon: icon('artist')});
  if (nav.length) items.push('-', ...nav);
 }
 const model = songInfo(id, s);
 const extra = [
  {id: 'info', label: 'Song info and credits', icon: icon('info')},
  {id: 'copyInfo', label: 'Copy song info', icon: icon('copy')},
  {id: 'copyTitle', label: 'Copy title', icon: icon('copy')},
  {id: 'copyArtistTitle', label: 'Copy artist and title', icon: icon('copy')}
 ];
 if (model.copy.path) extra.push({id: 'copyPath', label: 'Copy file path', icon: icon('copy')});
 if (model.link) extra.push({id: 'copyLink', label: 'Copy ' + model.link.service + ' link', icon: icon('copy')});
 extra.push({id: 'share', label: 'Share', icon: icon('share')});
 addBlock(items, extra);
 return items;
}
export function runSongPick(id, pick, opts = {}) {
 const s = song(id);
 if (!s) return false;
 if (pick === 'info') return openSongInfo(id);
 if (pick === 'copyInfo' || pick === 'copyTitle' || pick === 'copyArtistTitle' || pick === 'copyPath' || pick === 'copyLink') { copySongField(id, pick); return true; }
 if (pick === 'share') { shareSong(id); return true; }
 if (pick === 'play') { if (opts.playable !== false) A.playSong(id); return true; }
 if (pick === 'next') { if (opts.playable !== false) A.queueNext([id]); return true; }
 if (pick === 'queue') { if (opts.playable !== false) A.addToQueue([id]); return true; }
 if (pick === 'like') { toggleLike(id); return true; }
 if (pick === 'lib' && !s.apple && !isLocal()) {
  if (store.library.has(id)) store.library.delete(id); else store.library.add(id);
  save();
  toast(store.library.has(id) ? 'Added to your library' : 'Removed from your library');
  if (route.name === 'library') renderView({keepFocus: true});
  return true;
 }
 if (pick === 'album' && s.albumId) { go({name: 'album', id: s.albumId}); return true; }
 if (pick === 'artist') {
  if (s.artistId) go({name: 'artist', id: s.artistId});
  else { const credits = appleCredits(s); if (credits.length) go({name: 'appleArtist', id: credits[0].id}); }
  return true;
 }
 if (pick.startsWith('pl:')) {
  const p = store.playlists.find(x => x.id === pick.slice(3));
  if (!p) return false;
  p.songIds.push(id); save(); loadLibrary(Lib.data); renderPlaylists();
  toast('Added to ' + p.title);
  if (route.name === 'playlist' && route.id === p.id) renderView({keepFocus: true});
  return true;
 }
 return false;
}
export function openSongContextMenu(id, at, opts = {}) {
 const items = songMenuItems(id, opts);
 if (!items.length) return false;
 const choose = pick => runSongPick(id, pick, opts);
 if (opts.btn) openMenu(opts.btn, items, {align: 'right', returnTo: opts.returnTo || opts.btn, onPick: choose});
 else openMenu(null, items, {at, returnTo: opts.returnTo || null, onPick: choose});
 return true;
}
/* Older callers keep the same song menu at a pointer position. */
export function songMenu(id, at) { return openSongContextMenu(id, at); }

/* ---------- Likes, library, playlists ---------- */
/* The L shortcut likes the current song through the same path as every heart: local songs keep store.likes, Apple
   catalog songs keep the Banana-owned like on this PC, and SoundCloud and unresolved Apple items are left alone. */
export function likeCurrentShortcut() {
 const s = curSong();
 if (!s || s.sc) return false;
 if (s.apple) {
  const catalog = s.identity && typeof s.identity.catalog === 'string' ? s.identity.catalog : null;
  if (!catalog) return false;
  toggleLike(s.id);
  return true;
 }
 toggleLike(s.id);
 toast(store.likes.has(s.id) ? 'Added ' + s.title + ' to liked songs' : 'Removed ' + s.title + ' from liked songs');
 return true;
}

/* One Banana-owned local like path for every song. Local songs keep store.likes by page id. Apple Music search and
   browse songs are keyed by their stable catalog id in store.appleLikes, since the host exposes no rating write and the
   Apple Favorites feed stays read-only; this is a like on this PC only, never shown as synced to Apple Music. */
export function toggleLike(id) {
 const s = song(id);
 if (!s) return;
 const catalog = s.apple && s.identity && typeof s.identity.catalog === 'string' ? s.identity.catalog : null;
 if (catalog) {
  const on = !store.appleLikes[catalog];
  if (on) {
   store.appleLikes[catalog] = {catalog, title: String(s.title || '').slice(0, 256), artist: String(s.artistName || '').slice(0, 256), album: String(s.albumName || '').slice(0, 256), durationMs: Math.max(0, Math.round(s.durationMs || 0)), likedAt: nextAppleLikeAt()};
   trimAppleLikes();
  } else delete store.appleLikes[catalog];
  save();
  updateLikeControls(id, on);
  if (route.name === 'liked') renderView({keepFocus: true});
  toast(on ? 'Added to Liked songs on this PC' : 'Removed from Liked songs');
  return;
 }
 const on = !store.likes.has(id);
 if (on) store.likes.add(id); else store.likes.delete(id);
 save();
 updateLikeControls(id, on);
 if (route.name === 'liked') renderView({keepFocus: true});
}
function updateLikeControls(id, on) {
 const s = song(id);
 if (!s) return;
 const apple = !!(s.apple && s.identity && typeof s.identity.catalog === 'string');
 const selector = apple ? '.heart[data-like-key="' + CSS.escape('apple:' + s.identity.catalog) + '"]' : '.heart[data-id="' + CSS.escape(id) + '"]';
 const label = apple ? (on ? 'Unlike ' : 'Like ') + s.title + ' in Banana' : (on ? 'Remove ' : 'Like ') + s.title + (on ? ' from liked songs' : '');
 $$(selector).forEach(b => {
  b.setAttribute('aria-pressed', String(on));
  b.setAttribute('aria-label', label);
  // The one shared heart animation (ui/heart.js): the pop on every click, plus the burst when the click liked the
  // song. Reduced motion removes the animation in CSS and keeps the instant fill.
  popHeart(b, on);
 });
}
export function newPlaylist() {
 let n = 1; const names = new Set([...Lib.playlists.values()].map(p => p.title));
 while (names.has('My playlist ' + n)) n++;
 const p = {id: 'local.pl.' + Date.now().toString(36), title: 'My playlist ' + n, source: 'banana', cover: fallbackCover('pl' + Date.now()), songIds: []};
 store.playlists.push(p); store.plPlayed[p.id] = Date.now(); save(); loadLibrary(Lib.data);
 go({name: 'playlist', id: p.id}, {focus: false});
 const t = $('#plTitle'); if (t) { t.focus(); const r = document.createRange(); r.selectNodeContents(t); const sel = getSelection(); sel.removeAllRanges(); sel.addRange(r); }
}
