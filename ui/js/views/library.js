import {localLibraryIds} from '../logic/libraryOrder.js';
import {providerLikedIds} from '../providers.js';
import {Lib, isLocal, song, store} from '../state.js';
import {listPage} from './shared.js';

export function libraryIds() {
 if (isLocal()) return localLibraryIds(Lib);
 return [...Lib.songs.values()].filter(s => store.library.has(s.id)).sort((a, b) => (store.recent.indexOf(a.id) + 1 || 999) - (store.recent.indexOf(b.id) + 1 || 999)).map(s => s.id);
}
export function viewLibrary() {
 const empty = isLocal() ? 'No songs yet. Banana lists the music it finds in your folders here.' : 'Songs you add to your library show up here.';
 return listPage('Library', libraryIds(), 'library', {kind: 'library', id: 'library', title: 'Library'}, empty);
}
export function viewLiked() { const ids = [...new Set([...store.likes, ...providerLikedIds()])].filter(id => song(id)).reverse(); return listPage('Liked songs', ids, 'liked', {kind: 'liked', id: 'liked', title: 'Liked songs'}, 'Tap the heart on a song to keep it here.'); }
