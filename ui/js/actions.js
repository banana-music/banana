import {A} from './host.js';
import {fallbackCover} from './logic/color.js';
import {go, route} from './router.js';
import {Lib, isLocal, loadLibrary, save, song, store} from './state.js';
import {$, $$} from './ui/dom.js';
import {openMenu} from './ui/menu.js';
import {toast} from './ui/toast.js';
import {renderView} from './views/index.js';
import {renderPlaylists} from './views/sidebar.js';

export function songMenu(id, at) {
 const s = song(id); if (!s) return;
 const mine = [...Lib.playlists.values()].filter(p => p.local);
 const items = [{id: 'next', label: 'Play next'}, {id: 'like', label: store.likes.has(id) ? 'Remove from liked songs' : 'Add to liked songs'}];
 if (!isLocal()) items.push({id: 'lib', label: store.library.has(id) ? 'Remove from library' : 'Add to library'});
 if (mine.length) { items.push('-'); for (const p of mine) items.push({id: 'pl:' + p.id, label: 'Add to ' + p.title}); }
 items.push('-'); if (s.albumId) items.push({id: 'album', label: 'Go to album'}); if (s.artistId) items.push({id: 'artist', label: 'Go to artist'});
 openMenu(null, items, {at, onPick: mi => {
  if (mi === 'next') A.queueNext([id]);
  else if (mi === 'like') toggleLike(id);
  else if (mi === 'lib' && !isLocal()) { if (store.library.has(id)) store.library.delete(id); else store.library.add(id); save(); toast(store.library.has(id) ? 'Added to your library' : 'Removed from your library'); if (route.name === 'library') renderView({keepFocus: true}); }
  else if (mi === 'album') go({name: 'album', id: s.albumId});
  else if (mi === 'artist') go({name: 'artist', id: s.artistId});
  else if (mi.startsWith('pl:')) { const p = store.playlists.find(x => x.id === mi.slice(3)); if (p) { p.songIds.push(id); save(); loadLibrary(Lib.data); renderPlaylists(); toast('Added to ' + p.title); if (route.name === 'playlist' && route.id === p.id) renderView({keepFocus: true}); } }
 }});
}

/* ---------- Likes, library, playlists ---------- */
export function toggleLike(id) {
 if (!song(id)) return;
 const on = !store.likes.has(id);
 if (on) store.likes.add(id); else store.likes.delete(id);
 save();
 $$('.heart[data-id="' + CSS.escape(id) + '"]').forEach(b => { b.setAttribute('aria-pressed', on); b.setAttribute('aria-label', (on ? 'Remove ' : 'Like ') + song(id).title + (on ? ' from liked songs' : '')); });
 if (route.name === 'liked') renderView({keepFocus: true});
}
export function newPlaylist() {
 let n = 1; const names = new Set([...Lib.playlists.values()].map(p => p.title));
 while (names.has('My playlist ' + n)) n++;
 const p = {id: 'local.pl.' + Date.now().toString(36), title: 'My playlist ' + n, source: 'banana', cover: fallbackCover('pl' + Date.now()), songIds: []};
 store.playlists.push(p); store.plPlayed[p.id] = Date.now(); save(); loadLibrary(Lib.data);
 go({name: 'playlist', id: p.id}, {focus: false});
 const t = $('#plTitle'); if (t) { t.focus(); const r = document.createRange(); r.selectNodeContents(t); const sel = getSelection(); sel.removeAllRanges(); sel.addRange(r); }
}
