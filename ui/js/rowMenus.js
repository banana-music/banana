import {A} from './host.js';
import {canProviderBrowse, providerCollectionState} from './addons.js';
import {appleContextTarget, openAppleAlbumContextMenu, openAppleArtistContextMenu, openApplePlaylistContextMenu} from './appleBrowse.js';
import {openSongContextMenu} from './actions.js';
import {blockMenuItems, runBlockPick} from './dontRecommend.js';
import {regOf} from './browse/collections.js';
import {keyOk} from './logic/availability.js';
import {sortStateOf} from './logic/listTools.js';
import {cleanCredits, isSpotifyId, spotifyLink, spotifyRef} from './logic/spotify.js';
import {duplicatePlaylist, openPlaylistEditor} from './playlistEditing.js';
import {playlistRows} from './providers.js';
import {go, route} from './router.js';
import {scArtistFromTrack, scSetLink, scUserLink} from './soundcloud.js';
import {Lib, S, song, songFromMeta, store} from './state.js';
import {copyText} from './songInfo.js';
import {$} from './ui/dom.js';
import {icon} from './ui/icons.js';
import {openMenu} from './ui/menu.js';
import {toast} from './ui/toast.js';
import {onSearchInput} from './views/search.js';

/* ---------- Context menus for rows that are not Apple browse rows ----------
   Songs reuse the shared song menu in actions.js. Queue rows use the host's working jump/remove/skip/retry actions. Local
   playlists offer Play, Shuffle, Add to queue when at least one song can play, and Open unless that playlist is already on
   screen. Apple album/artist/playlist cards, headers and sidebar rows are resolved by appleBrowse.js. Text fields, search
   inputs and contenteditable titles keep the browser's own menu. */
export function isNativeContextTarget(t) {
 if (!t) return false;
 if (t.isContentEditable) return true;
 if (typeof t.closest !== 'function') return false;
 return !!t.closest('input, textarea, select, [contenteditable="true"], [contenteditable="plaintext-only"], [contenteditable=""]');
}

/* A menu opened from a visible More button anchors under/right of that button; a right-click menu opens at the pointer. */
function openAt(btn, at, items, onPick, returnTo) {
 if (btn) openMenu(btn, items, {align: 'right', returnTo: returnTo || btn, onPick});
 else openMenu(null, items, {at, returnTo: returnTo || null, onPick});
}

export function localPlaylistTarget(el) {
 if (!el || typeof el.closest !== 'function') return null;
 const card = el.closest('.plrow[data-act="go"][data-route="playlist"], .plcard[data-act="go"][data-route="playlist"]');
 if (card) return card.dataset.id && Lib.playlists.has(card.dataset.id) ? {id: card.dataset.id, anchor: card} : null;
 // A Home playlist card's More button sits beside the card button, inside the same wrapper.
 const wrap = el.closest('.plcardwrap');
 const inner = wrap && typeof wrap.querySelector === 'function' ? wrap.querySelector('.plcard[data-act="go"][data-route="playlist"]') : null;
 if (inner && inner.dataset.id && Lib.playlists.has(inner.dataset.id)) return {id: inner.dataset.id, anchor: inner};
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
 if (playable) items.push({id: 'play', label: 'Play', icon: icon('play')}, {id: 'shuffle', label: 'Shuffle', icon: icon('shuffle')}, {id: 'queue', label: 'Add to queue', icon: icon('queue')});
 if (!current) items.push({id: 'open', label: 'Open', icon: icon('right')});
 if (p.local) items.push('-', {id: 'edit', label: 'Edit details', icon: icon('edit')}, {id: 'duplicate', label: 'Duplicate', icon: icon('plus')});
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
 openAt(opts.btn || null, at, items, pick => runLocalPlaylistPick(id, pick), opts.returnTo || null);
 return true;
}

/* ---------- Up next queue rows ----------
   A queued entry can be jumped to, removed, or (when unavailable) skipped or retried. Entries without a safe host key
   have no working action yet, so they offer no custom menu and keep the native one. */
function queueButtonFor(row) {
 return row && typeof row.querySelector === 'function' ? row.querySelector('[data-act="rowMore"][data-key]') : null;
}
export function queueMenuTarget(el) {
 const row = el && typeof el.closest === 'function' ? el.closest('.uprow') : null;
 if (!row) return null;
 const own = el.dataset && el.dataset.key !== undefined ? el : null;
 const btn = queueButtonFor(row);
 const source = own || btn;
 if (!source || !source.dataset) return null;
 const raw = Number(source.dataset.key);
 if (!Number.isSafeInteger(raw) || raw < 0) return null;
 const fallback = {key: raw, song: row.dataset && row.dataset.song, unavailable: source.dataset.unavailable === 'true' ? true : undefined};
 const entry = S.up.find(e => e.key === raw) || fallback;
 const unavailable = !!entry.unavailable || source.dataset.unavailable === 'true';
 return {key: raw, songId: entry.song || (row.dataset && row.dataset.song) || '', title: (song(entry.song || (row.dataset && row.dataset.song)) || {}).title || '', unavailable, anchor: btn || row, entry};
}
export function queueMenuItems(entry) {
 if (!entry || !keyOk(entry.key)) return [];
 const items = [];
 if (entry.unavailable) items.push({id: 'skip', label: 'Skip', icon: icon('next')}, {id: 'retry', label: 'Retry', icon: icon('repeat')});
 else items.push({id: 'play', label: 'Play now', icon: icon('play')});
 items.push({id: 'remove', label: 'Remove from queue', icon: icon('minus')});
 // Up next is where Banana's own picks show up, so they can be refused from here too.
 const block = blockMenuItems(entry.songId || entry.song, icon);
 if (block.length) items.push('-', ...block);
 return items;
}
export function runQueuePick(entry, pick) {
 if (!entry || !keyOk(entry.key)) return false;
 if (runBlockPick(entry.songId || entry.song, pick)) return true;
 if (pick === 'play') { if (entry.unavailable) return false; A.jump(entry.key); return true; }
 if (pick === 'skip') { if (!entry.unavailable) return false; A.skipUnavailable(entry.key); return true; }
 if (pick === 'retry') { if (!entry.unavailable) return false; A.retry(entry.key); return true; }
 if (pick === 'remove') { A.remove(entry.key); return true; }
 return false;
}
export function openQueueContextMenu(entry, at, opts = {}) {
 const items = queueMenuItems(entry);
 if (!items.length) return false;
 openAt(opts.btn || null, at, items, pick => runQueuePick(entry, pick), opts.returnTo || (opts.btn ? null : entry.anchor || null));
 return true;
}

/* ---------- Artist names ----------
   A right-click or More on an artist's name offers what that artist can really do. An Apple Music artist link (a button
   with data-act="go" data-route="appleArtist") gets the same menu as an Apple artist card. A SoundCloud uploader has no
   page in Banana yet, so the menu copies the name or searches for it. A page marks such a name with
   data-artist-name="<name>" (and data-artist-source="soundcloud" when it is not inside a data-song row of a SoundCloud
   song). A Spotify artist is named by a link to its page (data-route="spotifyArtist") or by the page's own header
   (data-artist-source="spotify"). An artist name inside a song row opens this menu instead of the song's. */
const ARTIST_NAME_MAX = 200;
export function artistMenuTarget(el) {
 if (!el || typeof el.closest !== 'function') return null;
 const appleBtn = el.closest('[data-act="go"][data-route="appleArtist"]');
 if (appleBtn && appleBtn.dataset && appleBtn.dataset.id) {
  return {kind: 'artist', source: 'apple', id: appleBtn.dataset.id, title: appleBtn.dataset.title || '', anchor: appleBtn};
 }
 const named = el.closest('[data-artist-name]');
 if (!named || !named.dataset) return null;
 const name = String(named.dataset.artistName || '').replace(/\s+/g, ' ').trim().slice(0, ARTIST_NAME_MAX);
 if (!name) return null;
 const d = named.dataset, id = d.route === 'spotifyArtist' ? d.id : d.artistSource === 'spotify' ? d.artistId : null;
 if (isSpotifyId(id)) return {kind: 'artist', source: 'spotify', name, id, anchor: named};
 const row = typeof named.closest === 'function' ? named.closest('[data-song]') : null;
 const owner = row && row.dataset ? song(row.dataset.song) : null;
 const source = named.dataset.artistSource || (owner && owner.sc ? 'soundcloud' : '');
 const ref = scUserLink(named.dataset.artistRef) || (owner && owner.sc ? scArtistFromTrack(owner.sc.link) : null);
 return source === 'soundcloud' ? {kind: 'artist', source, name, ref, anchor: named} : null;
}
function openExternalUrl(url) {
 if (!url || typeof document === 'undefined') return false;
 const a = document.createElement('a');
 if (!a || typeof a.click !== 'function') return false;
 a.href = url; a.target = '_blank'; a.rel = 'noopener noreferrer';
 a.click();
 return true;
}
export function artistMenuItems(target) {
 if (!target || target.kind !== 'artist' || !['soundcloud', 'spotify'].includes(target.source) || !target.name) return [];
 const items = [];
 if (target.source === 'spotify') {
  if (canProviderBrowse('spotify') && !(route.name === 'spotifyArtist' && route.id === target.id)) items.push({id: 'open', label: 'Go to artist', icon: icon('artist')});
  items.push({id: 'copyName', label: 'Copy artist name', icon: icon('copy')}, {id: 'search', label: 'Search for artist', icon: icon('search')},
   {id: 'copyLink', label: 'Share', icon: icon('share')}, '-', {id: 'openExternal', label: 'Open on Spotify', icon: icon('external')});
  return items;
 }
 const samePage = route.name === 'scArtist' && target.ref && route.id === target.ref;
 const browseOn = !!(target.ref && canProviderBrowse('soundcloud'));
 if (browseOn && !samePage) {
  items.push({id: 'open', label: 'Go to artist', icon: icon('artist')});
 }
 items.push({id: 'copyName', label: 'Copy artist name', icon: icon('copy')}, {id: 'search', label: 'Search for artist', icon: icon('search')});
 if (browseOn) {
  items.push({id: 'copyLink', label: 'Share', icon: icon('share')}, '-', {id: 'openExternal', label: 'Open on SoundCloud', icon: icon('external')});
 }
 return items;
}
export function searchForArtist(name) {
 const text = String(name || '').replace(/\s+/g, ' ').trim().slice(0, ARTIST_NAME_MAX);
 if (!text) return false;
 const box = $('#q');
 if (box) box.value = text;
 onSearchInput(text);
 if (box && typeof box.focus === 'function') box.focus();
 return true;
}
export function runArtistPick(target, pick) {
 if (!target || !target.name) return false;
 const link = target.source === 'spotify' ? spotifyLink('artist', target.id) : target.ref;
 if (pick === 'open' && target.source === 'spotify') { go({name: 'spotifyArtist', id: target.id}); return true; }
 if (pick === 'open' && target.ref && canProviderBrowse('soundcloud')) { go({name: 'scArtist', id: target.ref}); return true; }
 if (pick === 'search') return searchForArtist(target.name);
 if (pick === 'copyName') {
  copyText(target.name).then(ok => toast(ok ? 'Copied artist name' : 'Couldn\'t copy to clipboard.'));
  return true;
 }
 if (pick === 'copyLink' && link) {
  copyText(link).then(ok => toast(ok ? 'Link copied' : 'Couldn\'t copy to clipboard.'));
  return true;
 }
 if (pick === 'openExternal' && link) return openExternalUrl(link);
 return false;
}
export function openScCollectionContextMenu(btn, rawRef, rawArtistRef, at = null, returnTo = btn) {
 const ref = scSetLink(rawRef);
 if (!ref) return false;
 const artistRef = scUserLink(rawArtistRef);
 const items = [];
 if (artistRef && canProviderBrowse('soundcloud')) items.push({id: 'artist', label: 'Go to artist', icon: icon('artist')});
 items.push({id: 'copyLink', label: 'Share', icon: icon('share')}, '-', {id: 'openExternal', label: 'Open on SoundCloud', icon: icon('external')});
 openAt(btn || null, at, items, pick => {
  if (pick === 'artist' && artistRef) go({name: 'scArtist', id: artistRef});
  else if (pick === 'copyLink') copyText(ref).then(ok => toast(ok ? 'Link copied' : 'Couldn\'t copy to clipboard.'));
  else if (pick === 'openExternal') openExternalUrl(ref);
 }, returnTo || null);
 return true;
}
/* More on a Spotify album page. */
export function openSpotifyAlbumMenu(btn, id) {
 const link = spotifyLink('album', id), entry = link && providerCollectionState('spotify', spotifyRef('album', id));
 if (!entry || entry.state !== 'done') return false;
 const artist = cleanCredits(entry.collection.artists)[0], ids = entry.tracks.filter(t => t?.identity?.addon).map(songFromMeta);
 const items = [];
 if (ids.length) items.push({id: 'next', label: 'Play next', icon: icon('next')}, {id: 'queue', label: 'Add to queue', icon: icon('queue')});
 if (artist) items.push({id: 'artist', label: 'Go to artist', icon: icon('artist')});
 if (items.length) items.push('-');
 items.push({id: 'copyLink', label: 'Share', icon: icon('share')}, {id: 'openExternal', label: 'Open on Spotify', icon: icon('external')});
 openAt(btn, null, items, pick => {
  if (pick === 'next') A.queueNext(ids);
  else if (pick === 'queue') A.addToQueue(ids);
  else if (pick === 'artist') go({name: 'spotifyArtist', id: artist.id});
  else if (pick === 'copyLink') copyText(link).then(ok => toast(ok ? 'Link copied' : 'Couldn\'t copy to clipboard.'));
  else if (pick === 'openExternal') openExternalUrl(link);
 }, btn);
 return true;
}
export function openArtistContextMenu(target, at, opts = {}) {
 if (target && target.source === 'apple') return openAppleArtistContextMenu(target, at, {btn: opts.btn || null, returnTo: opts.returnTo || null});
 const items = artistMenuItems(target);
 if (!items.length) return false;
 openAt(opts.btn || null, at, items, pick => runArtistPick(target, pick), opts.returnTo || (opts.btn ? null : target.anchor || null));
 return true;
}

/* Opens the right menu for a right-click, Shift+F10/Menu key or visible More button on `el`; false means native. */
export function openContextMenuFor(el, at, opts = {}) {
 if (!el || isNativeContextTarget(el)) return false;
 const btn = opts.btn || null;
 const wantedReturn = opts.returnTo || null;
 const apple = appleContextTarget(el);
 if (apple) {
  const back = wantedReturn || btn || apple.anchor || null;
  if (apple.kind === 'song') return openSongContextMenu(apple.id, at, {playable: apple.playable, btn, returnTo: back});
  if (apple.kind === 'playlist') return openApplePlaylistContextMenu(apple, at, {btn, returnTo: back});
  if (apple.kind === 'album') return openAppleAlbumContextMenu(apple, at, {btn, returnTo: back});
  if (apple.kind === 'artist') return openAppleArtistContextMenu(apple, at, {btn, returnTo: back});
 }
 const queueRow = typeof el.closest === 'function' ? el.closest('.uprow') : null;
 if (queueRow) {
  const queue = queueMenuTarget(el);
  return queue ? openQueueContextMenu(queue, at, {btn, returnTo: wantedReturn || btn || queue.anchor}) : false;
 }
 // An artist's name inside a song row or card has its own menu: the click is about the artist, not the song.
 const artist = artistMenuTarget(el);
 if (artist) return openArtistContextMenu(artist, at, {btn, returnTo: wantedReturn || btn || artist.anchor});
 // The playing song's cover, title and artist line (play bar, big cover, Now playing, full screen) open its song menu.
 const now = typeof el.closest === 'function' ? el.closest('#barNow .barcover, #barNow .tl, #barNow .ar, #sideCover, #np .nptitle, #np .bigart, #fs .fs-art, #fs .fs-ti') : null;
 if (now && S.cur && song(S.cur.song)) return openSongContextMenu(S.cur.song, at, {playable: !S.cur.unavailable, btn, returnTo: wantedReturn || btn || el});
 const songEl = typeof el.closest === 'function' ? el.closest('[data-song]') : null;
 if (songEl) {
  const id = songEl.dataset.song;
  if (!id || !song(id)) return false;
  const unavailable = songEl.dataset.unavailable === 'true' || !!(songEl.classList && songEl.classList.contains('off'));
  const playlist = route.name === 'playlist' ? Lib.playlists.get(route.id) : null;
  const tr = typeof songEl.closest === 'function' ? songEl.closest('.tt tbody tr') : null;
  const index = tr && tr.dataset ? Number(tr.dataset.playlistIndex !== undefined ? tr.dataset.playlistIndex : tr.dataset.i) : NaN;
  const playlistEdit = playlist && playlist.local && tr && Number.isInteger(index) && index >= 0
   ? {id: playlist.id, title: playlist.title, index, count: Array.isArray(playlist.songIds) ? playlist.songIds.length : 0, canReorder: !sortStateOf(store.listSort, 'playlist:' + playlist.id).key} : null;
  // A row of an Apple list names itself, so its menu can offer to take it out of that playlist.
  const x = tr ? regOf(tr) : null, appleRow = x && x.entry && x.item ? {entry: x.entry, item: x.item} : null;
  const songOpts = {appleRow, playable: !unavailable && (!appleRow || appleRow.item.availability === 'playable'), btn, returnTo: wantedReturn || btn || songEl};
  return openSongContextMenu(id, at, playlistEdit ? {...songOpts, playlistEdit} : songOpts);
 }
 // A playlist of the signed-in SoundCloud account, in the sidebar.
 const scRow = typeof el.closest === 'function' ? el.closest('.plrow[data-route="scCollection"]') : null;
 if (scRow) return openScCollectionContextMenu(null, scRow.dataset.id, null, at, scRow);
 const list = localPlaylistTarget(el);
 if (list) return openLocalPlaylistContextMenu(list.id, at, {btn, returnTo: wantedReturn || btn || list.anchor});
 return false;
}
