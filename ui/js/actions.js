import {showsLikedLibrary} from './logic/appleLibrary.js';
import {A} from './host.js';
import {canProviderBrowse} from './addons.js';
import {fallbackCover} from './logic/color.js';
import {go, route} from './router.js';
import {Lib, addonSong, albumTitle, curSong, currentLikeId, ensureScLikeSongs, heldScLength, isLikedSong, likeSlot, loadLibrary, nextAppleLikeAt, save, song, store, trimAppleLikes} from './state.js';
import {openList} from './browse/collections.js';
import {$, $$} from './ui/dom.js';
import {popHeart} from './ui/heart.js';
import {appleCredits, spotifyCredits} from './ui/links.js';
import {sameRef} from './logic/appleWire.js';
import {shownWhere} from './menuRule.js';
import {removePlaylistTrack} from './playlistEditing.js';
import {playlistArt} from './ui/art.js';
import {appleNotHere} from './providers.js';
import {icon} from './ui/icons.js';
import {openMenu} from './ui/menu.js';
import {toast} from './ui/toast.js';
import {startRadio} from './radio.js';
import {pcOrMac} from './shortcuts.js';
import {blockMenuItems, runBlockPick} from './dontRecommend.js';
import {isFavoriteOnly, isHearted, sendLikes, sendUnlikes} from './appleFavorites.js';
import {applePlaylistItems, appleRowRemovable, appleWritable, liveCard, removeFromApplePlaylist, saveToAppleLibrary} from './appleLibraryWrites.js';
import {openSongInfo, shareSong} from './songInfo.js';
import {canAdd, playNextLink, queueLink, scArtistFromTrack, scLink} from './soundcloud.js';
import {renderView} from './views/index.js';
import {heartLabel, streamedLikeLabel} from './views/shared.js';
import {renderPlaylists} from './views/sidebar.js';

/* ---------- Row context menus for songs ----------
   Shared by the table, card and artist-row context menus. Every item is a real action, and none repeats what the row already
   shows (menuRule.js): `opts.shown` says what that is. An unavailable row keeps only the items that do work. A SoundCloud item
   plays through the host's link path and can be liked on this PC, but has no library, playlists or radio. */
const localPlaylists = () => [...Lib.playlists.values()].filter(p => p.local);
const addBlock = (items, block) => { if (!block.length) return; if (items.length) items.push('-'); items.push(...block); };
const likeItem = id => isHearted(id)
 ? {id: 'like', label: isFavoriteOnly(id) ? 'Remove from Apple Music favorites' : 'Unlike song', icon: icon('heart').replace('fill="none"', 'fill="currentColor"')}
 : {id: 'like', label: 'Like song', icon: icon('heart')};
/* The second list of "Add to playlist": a new playlist, then the listener's own. A Banana playlist holds local songs and an Apple
   Music playlist holds Apple songs, so several songs of both kinds get both lists, each under its name. `local` and `apple` are
   the ids of the songs each list would take; a playlist that already holds all of its ids gets a check. */
const songWords = n => n + (n === 1 ? ' song' : ' songs');
export function playlistChoices(local, apple, list) {
 const items = [], both = local.length > 0 && apple.length > 0;
 const add = (name, group, n, own) => { if (both) items.push({heading: name + ', ' + songWords(n), group}, ...own.map(it => ({...it, group}))); else items.push(...own); };
 const own = p => { const have = new Set(p.songIds); return {id: 'pl:' + p.id, label: p.title, icon: playlistArt(p), holds: local.every(id => have.has(id))}; };
 if (local.length) add('Banana', 'banana', local.length, [{id: 'plNew', label: 'New playlist', icon: icon('plus')}, ...localPlaylists().map(own)]);
 if (apple.length) add('Apple Music', 'apple', apple.length, [...list.items.map(it => ({...it, holds: list.holds(it.id, apple)})), {id: 'appleSave', label: 'Apple Music library', icon: icon('library')}]);
 return {title: 'Add to playlist', items};
}
export const addToPlaylistItem = (local, apple, list) => ({id: 'addTo', label: 'Add to playlist', icon: icon('playlist'), sub: playlistChoices(local, apple, list)});
/* A song only Up next knows has an id that ends with this session, so no playlist may keep it. */
export const keepableSong = id => playlistableSong(id) && !song(id).transient;

/* The artist and album pages of a song, or null where there is none. */
function artistPage(s) {
 if (s.artistId) return {name: 'artist', id: s.artistId};
 if (s.sc) { const ref = canProviderBrowse('soundcloud') ? scArtistFromTrack(scLink(s.sc.link)) : null; return ref ? {name: 'scArtist', id: ref} : null; }
 const spotify = spotifyCredits(s)[0], apple = appleCredits(s)[0];
 return spotify ? {name: 'spotifyArtist', id: spotify.id} : apple ? {name: 'appleArtist', id: apple.id} : null;
}
const samePage = page => route.name === page.name && route.id === page.id;
const isAlbumPage = s => s.albumId ? samePage({name: 'album', id: s.albumId}) : route.name === 'appleList' && route.view === 'albumTracks' && sameRef(route.ref, s.appleAlbum);

export function songMenuItems(id, opts = {}) {
 const s = song(id);
 if (!s) return [];
 const shown = opts.shown || {}, playable = opts.playable !== false && !appleNotHere(s) && (!s.sc || (!!scLink(s.sc.link) && canAdd()));
 const catalog = s.apple && s.identity && typeof s.identity.catalog === 'string' ? s.identity.catalog : null;
 const items = [];
 // The playing song has its heart and its place in the queue already.
 if (!opts.now) {
  if (playable) items.push({id: 'next', label: 'Play next', icon: icon('next')}, {id: 'queue', label: 'Add to queue', icon: icon('queue')});
  // An upload or an Apple row without a catalog id has no like, rather than one kept under an id that ends.
  if (likeableSong(id) && !shown.heart) items.push(likeItem(id));
 }
 // The Apple half changes the listener's Apple Music account, so it shows only while that is connected.
 const local = keepableSong(id), apple = appleWritable(id);
 if (local || apple) items.push(addToPlaylistItem(local ? [id] : [], apple ? [id] : [], apple ? opts.apple || applePlaylistItems() : null));
 const around = [];
 // Local songs start a scored local radio; Apple catalog songs with a credited host artist ask for Banana's documented
 // Similar artists mix. SoundCloud and add-on songs have nothing to draw a mix from.
 if (playable && !s.sc && !addonSong(s)) {
  if (!s.apple) around.push({id: 'radio', label: 'Start radio', icon: icon('radio')});
  else if (catalog && appleCredits(s).some(c => c && typeof c.id === 'string')) around.push({id: 'radio', label: 'Similar artists mix', icon: icon('radio')});
 }
 const artist = artistPage(s);
 if (!s.sc && (s.albumId || s.appleAlbum) && !shown.album && !isAlbumPage(s)) around.push({id: 'album', label: 'Go to album', icon: icon('album')});
 if (artist && !shown.artist && !samePage(artist)) around.push({id: 'artist', label: 'Go to artist', icon: icon('artist')});
 around.push(...blockMenuItems(id, icon));
 if (opts.playlistEdit) around.push({id: 'plremove', label: 'Remove from ' + opts.playlistEdit.title, icon: icon('minus')});
 if (appleRowRemovable(opts.appleRow)) around.push({id: 'appleRemove', label: 'Remove from ' + liveCard(opts.appleRow.entry.detail).title, icon: icon('minus')});
 addBlock(items, around);
 addBlock(items, [{id: 'info', label: 'Song info', icon: icon('info')}, {id: 'share', label: 'Share', icon: icon('share')}]);
 return items;
}
export function runSongPick(id, pick, opts = {}) {
 const s = song(id);
 if (!s) return false;
 if (runBlockPick(id, pick)) return true;
 if (pick === 'radio') { if (opts.playable === false) return false; return startRadio(id); }
 if (s.sc && (pick === 'next' || pick === 'queue')) {
  const link = scLink(s.sc.link);
  if (!link || opts.playable === false) return false;
  (pick === 'next' ? playNextLink : queueLink)(link);
  return true;
 }
 if (pick === 'info') return openSongInfo(id);
 if (pick === 'share') { shareSong(id); return true; }
 if (pick === 'next') { if (opts.playable !== false) A.queueNext([id]); return true; }
 if (pick === 'queue') { if (opts.playable !== false) A.addToQueue([id]); return true; }
 if (pick === 'plremove') return !!opts.playlistEdit && removePlaylistTrack(opts.playlistEdit.id, opts.playlistEdit.index, id).ok;
 if (pick === 'like') { toggleLike(id); return true; }
 if (pick === 'appleSave') return saveToAppleLibrary([id]);
 if (pick.startsWith('apl')) return appleWritable(id) && (opts.apple || applePlaylistItems()).pick(pick, [id]);
 if (pick === 'appleRemove') return removeFromApplePlaylist(opts.appleRow);
 if (pick === 'album' && s.albumId) { go({name: 'album', id: s.albumId}); return true; }
 if (pick === 'album' && s.appleAlbum) { openList('albumTracks', s.appleAlbum, albumTitle(s)); return true; }
 if (pick === 'artist') { const page = artistPage(s); if (page) go(page); return !!page; }
 if (pick === 'plNew') return keepableSong(id) && !!newPlaylist([id]);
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
/* `opts.from` is what was clicked: what its row or card shows stays out of the menu. */
export function openSongContextMenu(id, at, opts = {}) {
 // The Apple playlists keep the places they had when the menu opened, so a refresh cannot turn a pick into another one.
 const own = {...opts, shown: opts.shown || shownWhere(opts.from), apple: appleWritable(id) ? applePlaylistItems() : null};
 const items = songMenuItems(id, own);
 if (!items.length) return false;
 const choose = pick => runSongPick(id, pick, own);
 if (opts.btn) openMenu(opts.btn, items, {align: 'right', returnTo: opts.returnTo || opts.btn, onPick: choose});
 else openMenu(null, items, {at, returnTo: opts.returnTo || null, onPick: choose});
 return true;
}

/* ---------- Likes, library, playlists ---------- */
/* The L shortcut likes the current song through the same path as every heart: local songs keep store.likes, Apple catalog and
   SoundCloud songs keep the Banana-owned like on this PC, and unresolved Apple items are left alone. */
export function likeCurrentShortcut() {
 const playing = curSong();
 const s = playing && (song(currentLikeId(playing)) || playing);
 if (!s) return false;
 if (addonSong(s)) return false;
 if (s.apple || s.sc) {
  if (!likeSlot(s)) return false;
  toggleLike(s.id);
  return true;
 }
 toggleLike(s.id);
 toast(store.likes.has(s.id) ? 'Added ' + s.title + ' to liked songs' : 'Removed ' + s.title + ' from liked songs');
 return true;
}

/* One Banana-owned local like path for every song. Local songs keep store.likes by page id. Apple Music search and
   browse songs are keyed by their stable catalog id in store.appleLikes, and SoundCloud songs by their public link in
   store.scLikes. setLiked only changes Banana's own list, whoever calls it. A click that likes or unlikes an Apple song also
   hands it to sendLikes or sendUnlikes (appleFavorites.js), which ask Apple Music for it; nothing else does. */
/* A song Banana can keep a like for: a local song, an Apple catalog song or a SoundCloud song (an unresolved Apple row and a
   SoundCloud playlist cannot, nor can a song only an add-on can play). */
export const likeableSong = id => { const s = song(id); return !!s && (!!likeSlot(s) || (!s.sc && !s.apple && !addonSong(s))); };
/* Sets one like to `on` (a no-op when it already is) and updates every heart for it. `render: false` leaves the Liked songs
   page alone, for a batch that redraws it once. Returns whether anything changed. */
export function setLiked(id, on, {render = true} = {}) {
 const s = song(id);
 if (!s) return false;
 const slot = likeSlot(s);
 if (slot) {
  const {list, key} = slot;
  if (!!list[key] === on) return false;
  if (on) {
   const kept = {title: String(s.title || '').slice(0, 256), artist: String(s.artistName || '').slice(0, 256), durationMs: Math.max(0, Math.round(s.durationMs || (s.sc && heldScLength(key)) || 0)), likedAt: nextAppleLikeAt(list)};
   list[key] = s.apple ? {catalog: key, album: String(s.albumName || '').slice(0, 256), ...kept} : kept;
   trimAppleLikes(list);
   if (s.sc) {
    ensureScLikeSongs();
    const liked = song('scLike:' + key);
    if (liked && s.art) liked.art = s.art;
    if (liked && kept.durationMs) liked.durationMs = kept.durationMs;
   }
  } else delete list[key];
 } else {
  if (s.sc || addonSong(s) || store.likes.has(id) === on) return false;
  if (on) store.likes.add(id); else store.likes.delete(id);
 }
 save();
 updateLikeControls(id, on);
 // The library list keeps its rows, and their hearts have just changed in place.
 if (render && route.name === 'liked' && !showsLikedLibrary(route)) renderView({keepFocus: true});
 return true;
}
/* Undo of an unlike changes the lists on Liked songs. */
const redrawLiked = () => { if (route.name === 'liked' && !showsLikedLibrary(route)) renderView({keepFocus: true}); };
export function toggleLike(id) {
 const s = song(id);
 if (!s) return;
 const slot = likeSlot(s);
 if (!slot && (s.sc || addonSong(s))) return;
 if (isFavoriteOnly(id)) {
  updateLikeControls(id, false);
  const asked = sendUnlikes([id], {after: redrawLiked, favoritesOnly: true});
  if (!asked) { drawHearts(); toast('Nothing was changed. Apple Music is still busy with your last likes.'); }
  // A request that could not leave has said so already.
  else if (asked.left) toast('Asking Apple Music to remove it from your favorites');
  return;
 }
 const on = !isLikedSong(id);
 setLiked(id, on);
 if (!slot) return;
 // Apple Music's answer brings its own message.
 const apple = on ? sendLikes([id]) > 0 : !!sendUnlikes([id], {after: redrawLiked});
 // With too many likes waiting nothing was asked, so a favorite at Apple still fills the heart.
 if (!on && !apple) drawHearts();
 toast(on ? (apple ? 'Added to Liked songs. Asking Apple Music too.' : 'Added to Liked songs on this ' + pcOrMac())
  : 'Removed from Liked songs' + (apple ? '. Asking Apple Music too.' : ''));
}
function updateLikeControls(id, on) {
 const s = song(id);
 if (!s) return;
 const slot = likeSlot(s);
 const selector = slot ? '.heart[data-like-key="' + CSS.escape(slot.name) + '"]' : '.heart[data-id="' + CSS.escape(id) + '"]';
 const label = slot ? streamedLikeLabel(s, on) : (on ? 'Remove ' : 'Like ') + s.title + (on ? ' from liked songs' : '');
 $$(selector).forEach(b => {
  b.setAttribute('aria-pressed', String(on));
  b.setAttribute('aria-label', label);
  // The one shared heart animation (ui/heart.js): the pop on every click, plus the burst when the click liked the
  // song. Reduced motion removes the animation in CSS and keeps the instant fill.
  popHeart(b, on);
 });
}
/* Puts the hearts of Apple songs right without drawing anything else again: all of them, or those of one song. */
export function drawHearts(catalog = null) {
 for (const b of $$(catalog ? '.heart[data-like-key="' + CSS.escape('apple:' + catalog) + '"]' : '.heart[data-like-key^="apple:"]')) {
  const s = song(b.dataset.id);
  if (!s) continue;
  const on = isHearted(s.id), label = heartLabel(s, on);
  if (b.getAttribute('aria-pressed') !== String(on)) b.setAttribute('aria-pressed', String(on));
  if (b.getAttribute('aria-label') !== label) b.setAttribute('aria-label', label);
 }
}
/* The songs a local playlist can hold: local library songs. A SoundCloud item and an Apple Music song cannot be added (their
   rows have no stable id Banana may keep). */
export const playlistableSong = id => { const s = song(id); return !!s && !s.sc && !s.apple && !addonSong(s); };
/* Adds songs to a local playlist, skipping ones already in it. Returns {p, added, skipped, before} (before is the list to
   restore for Undo), or null when the playlist is gone. */
export function addSongsToPlaylist(plId, ids) {
 const p = store.playlists.find(x => x.id === plId);
 if (!p) return null;
 const before = p.songIds.slice(), have = new Set(before), add = [];
 for (const id of ids) { if (!playlistableSong(id) || have.has(id)) continue; have.add(id); add.push(id); }
 if (add.length) { p.songIds.push(...add); refreshPlaylist(p.id); }
 return {p, added: add.length, skipped: ids.length - add.length, before};
}
export function restorePlaylistSongs(plId, ids) {
 const p = store.playlists.find(x => x.id === plId);
 if (!p) return;
 p.songIds = ids.slice(); refreshPlaylist(p.id);
}
function refreshPlaylist(id) {
 save(); loadLibrary(Lib.data); renderPlaylists();
 if (route.name === 'playlist' && route.id === id) renderView({keepFocus: true});
}
/* The words for what a batch add did: "Added 3 songs to Road trip", "Added 2 songs to Road trip, 1 was already there". */
export function addedText(r) {
 const n = r.added, w = k => k + (k === 1 ? ' song' : ' songs');
 if (!n) return r.skipped ? (r.skipped === 1 ? 'That song is' : 'Those songs are') + ' already in ' + r.p.title : 'Nothing to add to ' + r.p.title;
 return 'Added ' + w(n) + ' to ' + r.p.title + (r.skipped ? ', ' + r.skipped + (r.skipped === 1 ? ' was' : ' were') + ' already there' : '');
}
/* A new local playlist. With songs it is filled and left in place (the user is dragging or batch-adding, not naming); without
   them it opens with its name ready to type. */
export function newPlaylist(songIds = []) {
 let n = 1; const names = new Set([...Lib.playlists.values()].map(p => p.title));
 while (names.has('My playlist ' + n)) n++;
 const ids = []; for (const id of songIds) if (playlistableSong(id) && !ids.includes(id)) ids.push(id);
 const p = {id: 'local.pl.' + Date.now().toString(36), title: 'My playlist ' + n, source: 'banana', cover: fallbackCover('pl' + Date.now()), songIds: ids};
 store.playlists.push(p); store.plPlayed[p.id] = Date.now(); save(); loadLibrary(Lib.data);
 if (songIds.length) {
  renderPlaylists();
  toast(ids.length ? 'Created ' + p.title + ' with ' + ids.length + (ids.length === 1 ? ' song' : ' songs') : 'Created ' + p.title, () => { const i = store.playlists.findIndex(x => x.id === p.id); if (i >= 0) { store.playlists.splice(i, 1); save(); loadLibrary(Lib.data); renderPlaylists(); } });
  return p;
 }
 go({name: 'playlist', id: p.id}, {focus: false});
 const t = $('#plTitle'); if (t) { t.focus(); const r = document.createRange(); r.selectNodeContents(t); const sel = getSelection(); sel.removeAllRanges(); sel.addRange(r); }
 return p;
}
