import {showsLikedLibrary} from './logic/appleLibrary.js';
import {A} from './host.js';
import {canProviderBrowse} from './addons.js';
import {fallbackCover} from './logic/color.js';
import {go, route} from './router.js';
import {Lib, addonSong, albumTitle, curSong, currentLikeId, ensureScLikeSongs, heldScLength, isLikedSong, isLocal, likeSlot, loadLibrary, nextAppleLikeAt, save, song, store, trimAppleLikes} from './state.js';
import {openList} from './browse/collections.js';
import {$, $$} from './ui/dom.js';
import {popHeart} from './ui/heart.js';
import {appleCredits, spotifyCredits} from './ui/links.js';
import {appleSteps, stepAppleRow} from './appleReorder.js';
import {movePlaylistTrack, removePlaylistTrack} from './playlistEditing.js';
import {icon} from './ui/icons.js';
import {openMenu} from './ui/menu.js';
import {toast} from './ui/toast.js';
import {startRadio} from './radio.js';
import {blockMenuItems, runBlockPick} from './dontRecommend.js';
import {isFavoriteOnly, isHearted, sendLikes, sendUnlikes} from './appleFavorites.js';
import {appleRowRemovable, appleWritable, openApplePlaylistMenu, removeFromApplePlaylist, saveToAppleLibrary} from './appleLibraryWrites.js';
import {copySongField, openProviderLink, openSongInfo, shareSong, songInfo} from './songInfo.js';
import {canAdd, playLink, playNextLink, queueLink, scArtistFromTrack, scLink} from './soundcloud.js';
import {renderView} from './views/index.js';
import {heartLabel, streamedLikeLabel} from './views/shared.js';
import {renderPlaylists} from './views/sidebar.js';

/* ---------- Row context menus for songs ----------
   Shared by the table, card and artist-row context menus and reusable by a future search redesign. Every item is a real
   action: missing album or artist metadata leaves its navigation item out, an unavailable row keeps only the items that
   do work. A SoundCloud item plays through the host's link path (Play now, Play next, Add to queue), can be liked on this
   PC, and offers Song info, copy, share and Open on SoundCloud, never library, local playlists or radio. */
const localPlaylists = () => [...Lib.playlists.values()].filter(p => p.local);
const addBlock = (items, block) => { if (!block.length) return; if (items.length) items.push('-'); items.push(...block); };
const likeItem = id => isHearted(id)
 ? {id: 'like', label: isFavoriteOnly(id) ? 'Remove from Apple Music favorites' : 'Unlike song', icon: icon('heart').replace('fill="none"', 'fill="currentColor"')}
 : {id: 'like', label: 'Like song', icon: icon('heart')};
export function songMenuItems(id, opts = {}) {
 const s = song(id);
 if (!s) return [];
 const playable = opts.playable !== false;
 const apple = !!s.apple;
 const addon = addonSong(s);
 const catalog = apple && s.identity && typeof s.identity.catalog === 'string' ? s.identity.catalog : null;
 const items = [];
 const scUrl = s.sc ? scLink(s.sc.link) : null;
 if (s.sc) {
  // A SoundCloud track plays through the host's own link path, so the three play items only show where that path
  // exists (the desktop app). They need a canonical link. A SoundCloud song is liked on this PC by its link, like a heart
  // on its row; library, local playlists and radio never apply.
  if (playable && scUrl && canAdd()) items.push({id: 'play', label: 'Play now', icon: icon('play')}, {id: 'next', label: 'Play next', icon: icon('next')}, {id: 'queue', label: 'Add to queue', icon: icon('queue')});
  if (likeSlot(s)) items.push(likeItem(id));
  if (scUrl && canProviderBrowse('soundcloud') && scArtistFromTrack(scUrl)) {
   addBlock(items, [{id: 'artist', label: 'Go to artist', icon: icon('artist')}]);
  }
 } else {
  if (playable) {
   items.push({id: 'play', label: 'Play now', icon: icon('play')}, {id: 'next', label: 'Play next', icon: icon('next')}, {id: 'queue', label: 'Add to queue', icon: icon('queue')});
   // Local songs start a scored local radio; Apple catalog songs with a credited host artist ask for Banana's documented
   // Similar artists mix. SoundCloud rows skip this whole block, so they never offer radio either.
   if (addon) {
    // No radio: there is nothing of the add-on's to draw a mix from.
   } else if (apple) {
    if (catalog && appleCredits(s).some(c => c && typeof c.id === 'string')) items.push({id: 'radio', label: 'Similar artists mix', icon: icon('radio')});
   } else {
    items.push({id: 'radio', label: 'Start radio', icon: icon('radio')});
   }
  }
  // A catalog Apple song can be liked, in Banana and on Apple Music while it is connected (appleFavorites.js); an upload or
  // unresolved Apple row is left without a like item rather than storing a transient id.
  if (!addon && (!apple || catalog)) {
   items.push(likeItem(id));
  }
  if (!apple && !addon && !isLocal()) {
   const inLib = store.library.has(id);
   items.push({id: 'lib', label: inLib ? 'Remove from library' : 'Add to library', icon: icon(inLib ? 'minus' : 'plus')});
  }
  // Both change the listener's Apple Music account, so they show only while it is connected.
  if (appleWritable(id)) addBlock(items, [{id: 'applePl', label: 'Add to Apple Music playlist', icon: icon('playlist')}, {id: 'appleSave', label: 'Save to Apple Music library', icon: icon('plus')}]);
  const mine = apple || addon ? [] : localPlaylists();
  if (mine.length) {
   items.push('-');
   for (const p of mine) items.push({id: 'pl:' + p.id, label: 'Add to ' + p.title, icon: icon('playlist')});
  }
  const nav = [];
  if (s.albumId || s.appleAlbum) nav.push({id: 'album', label: 'Go to album', icon: icon('album')});
  if (s.artistId || (apple && appleCredits(s).length > 0) || spotifyCredits(s).length > 0) nav.push({id: 'artist', label: 'Go to artist', icon: icon('artist')});
  if (nav.length) items.push('-', ...nav);
 }
 addBlock(items, blockMenuItems(id, icon));
 const edit = opts.playlistEdit;
 if (edit) {
  const editItems = [];
  const canReorder = edit.canReorder !== false;
  if (canReorder && Number.isInteger(edit.index) && edit.index > 0) editItems.push({id: 'plmoveup', label: 'Move up', icon: icon('up')});
  if (canReorder && Number.isInteger(edit.index) && edit.index < edit.count - 1) editItems.push({id: 'plmovedown', label: 'Move down', icon: icon('down')});
  editItems.push({id: 'plremove', label: 'Remove from ' + edit.title, icon: icon('minus')});
  addBlock(items, editItems);
 }
 const steps = appleSteps(opts.appleRow), own = [];
 if (steps.up) own.push({id: 'appleUp', label: 'Move up', icon: icon('up')});
 if (steps.down) own.push({id: 'appleDown', label: 'Move down', icon: icon('down')});
 if (appleRowRemovable(opts.appleRow)) own.push({id: 'appleRemove', label: 'Remove from this playlist', icon: icon('minus')});
 if (own.length) addBlock(items, own);
 const model = songInfo(id, s);
 const extra = [{id: 'info', label: 'Song info and credits', icon: icon('info')}];
 // The info dialog has its own Copy song info button, so a SoundCloud menu keeps to the shorter list.
 if (!s.sc) extra.push({id: 'copyInfo', label: 'Copy song info', icon: icon('copy')});
 extra.push({id: 'copyTitle', label: 'Copy title', icon: icon('copy')}, {id: 'copyArtistTitle', label: 'Copy artist and title', icon: icon('copy')});
 if (model.copy.path) extra.push({id: 'copyPath', label: 'Copy file path', icon: icon('copy')});
 extra.push({id: 'share', label: 'Share', icon: icon('share')});
 addBlock(items, extra);
 // SoundCloud, Apple Music and Spotify songs open their own page in the default browser, never inside Banana.
 if (model.link) addBlock(items, [{id: 'open', label: 'Open on ' + model.link.service, icon: icon('external')}]);
 return items;
}
export function runSongPick(id, pick, opts = {}) {
 const s = song(id);
 if (!s) return false;
 if (runBlockPick(id, pick)) return true;
 if (pick === 'radio') { if (opts.playable === false) return false; return startRadio(id); }
 if (s.sc && (pick === 'play' || pick === 'next' || pick === 'queue')) {
  const link = scLink(s.sc.link);
  if (!link || opts.playable === false) return false;
  (pick === 'play' ? playLink : pick === 'next' ? playNextLink : queueLink)(link);
  return true;
 }
 if (pick === 'open') return openProviderLink(id);
 if (pick === 'info') return openSongInfo(id);
 if (pick === 'copyInfo' || pick === 'copyTitle' || pick === 'copyArtistTitle' || pick === 'copyPath') { copySongField(id, pick); return true; }
 if (pick === 'share') { shareSong(id); return true; }
 if (pick === 'play') { if (opts.playable !== false) A.playSong(id); return true; }
 if (pick === 'next') { if (opts.playable !== false) A.queueNext([id]); return true; }
 if (pick === 'queue') { if (opts.playable !== false) A.addToQueue([id]); return true; }
 if (opts.playlistEdit && (pick === 'plmoveup' || pick === 'plmovedown' || pick === 'plremove')) {
  const e = opts.playlistEdit;
  if (pick === 'plremove') return removePlaylistTrack(e.id, e.index, id).ok;
  if (e.canReorder === false) return false;
  return movePlaylistTrack(e.id, e.index, e.index + (pick === 'plmoveup' ? -1 : 1)).ok;
 }
 if (pick === 'like') { toggleLike(id); return true; }
 if (pick === 'applePl') return appleWritable(id) && openApplePlaylistMenu([id], opts);
 if (pick === 'appleSave') return saveToAppleLibrary([id]);
 if (pick === 'appleUp' || pick === 'appleDown') return stepAppleRow(opts.appleRow, pick === 'appleUp' ? -1 : 1);
 if (pick === 'appleRemove') return removeFromApplePlaylist(opts.appleRow);
 if (pick === 'lib' && !s.apple && !isLocal()) {
  if (store.library.has(id)) store.library.delete(id); else store.library.add(id);
  save();
  toast(store.library.has(id) ? 'Added to your library' : 'Removed from your library');
  if (route.name === 'library') renderView({keepFocus: true});
  return true;
 }
 if (pick === 'album' && s.albumId) { go({name: 'album', id: s.albumId}); return true; }
 if (pick === 'album' && s.appleAlbum) { openList('albumTracks', s.appleAlbum, albumTitle(s)); return true; }
 if (pick === 'artist') {
  if (s.artistId) go({name: 'artist', id: s.artistId});
  else if (s.sc && canProviderBrowse('soundcloud')) {
   const ref = scArtistFromTrack(scLink(s.sc.link));
   if (ref) go({name: 'scArtist', id: ref});
  } else if (addonSong(s)) { const credits = spotifyCredits(s); if (credits.length) go({name: 'spotifyArtist', id: credits[0].id}); }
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
 // The playlist list opens where this menu was.
 const choose = pick => runSongPick(id, pick, {...opts, at});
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
 toast(on ? (apple ? 'Added to Liked songs. Asking Apple Music too.' : 'Added to Liked songs on this PC')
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
