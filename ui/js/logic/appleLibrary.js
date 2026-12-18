/* Pure model for Apple Music on Library and Liked songs: which source and section is on screen, what a collection
   header may say from the values Apple really sent, where Favorites stands, and the one Apple Music playlists row
   the sidebar shows. No page state lives here. */
import {fallbackCover} from './color.js';
import {fmtTotal, plural} from './util.js';
import {LIBRARY_LINES as W} from './appleText.js';

export const LIB_SOURCES = ['pc', 'apple'];
export const LIB_SECTIONS = ['songs', 'albums', 'artists', 'playlists'];
export const LIKED_FILTERS = ['all', 'pc', 'apple'];
export const SECTION_VIEWS = {songs: 'librarySongs', albums: 'libraryAlbums', artists: 'libraryArtists', playlists: 'libraryPlaylists'};
/* The one row the sidebar adds for Apple Music. It opens Library at Apple Music playlists; the full library stays there. */
export const APPLE_PLAYLISTS_ROW = 'apple.library.playlists';

export const cleanLibSource = v => v === 'apple' ? 'apple' : 'pc';
export const cleanLibSection = v => LIB_SECTIONS.includes(v) ? v : 'songs';
export const cleanLikedFilter = v => LIKED_FILTERS.includes(v) ? v : 'all';

/* The route shapes. A local Library keeps its old {name:'library'} shape; Apple adds the source and section. */
export function libRoute(source, section = 'songs') {
 return source === 'apple' ? {name: 'library', source: 'apple', section: cleanLibSection(section)} : {name: 'library', source: 'pc'};
}
export function likedRoute(filter = 'all') {
 return {name: 'liked', filter: cleanLikedFilter(filter)};
}
export function libState(route) {
 const apple = !!(route && route.name === 'library' && route.source === 'apple');
 return {source: apple ? 'apple' : 'pc', section: apple ? cleanLibSection(route.section) : null};
}
export function likedState(route) {
 return {filter: cleanLikedFilter(route && route.name === 'liked' ? route.filter : undefined)};
}

/* The sections Apple Music actually offers for this account, in the page's order. Songs and Playlists are the
   confirmed reads; Albums and Artists appear only when the host advertises those views as enabled. */
export function sectionsFor(enabled) {
 if (!enabled) return [];
 const out = [];
 for (const s of LIB_SECTIONS) if (enabled[SECTION_VIEWS[s]] === true) out.push(s);
 return out;
}
export function activeSection(section, sections) {
 return sections.includes(section) ? section : (sections[0] || 'songs');
}
export const sectionLabel = section => W.sections[section] || W.sections.songs;

/* Counts in the page header, from loaded items only. A verified next page adds "shown". */
export function sectionMeta(section, entry) {
 if (!entry || entry.state !== 'done') return '';
 const n = Array.isArray(entry.items) ? entry.items.length : 0;
 if (!n) return '';
 const noun = section === 'songs' ? 'song' : section === 'playlists' ? 'playlist' : section === 'albums' ? 'album' : 'artist';
 return plural(n, noun, noun + 's') + (entry.complete === true ? '' : ' shown');
}

/* Where Apple Music Favorites stands. 'off' when Apple Music is not on this page at all, 'signedOut' before an
   account, 'unavailable' when the host has not proven the feed (no Retry: there is nothing to retry), 'loading',
   'empty', 'failed' for a request that can be retried, 'done' when rows are there. */
export function favoritesState({appleOn, connected, enabled, entry, supported = true}) {
 if (!appleOn) return 'off';
 if (!connected) return 'signedOut';
 if (enabled === null || enabled === undefined) return supported ? 'loading' : 'unavailable';
 if (enabled.favorites !== true) return 'unavailable';
 if (!entry || entry.state === 'idle' || entry.state === 'loading') return 'loading';
 if (entry.state === 'failed') return entry.error === 'favoritesUnavailable' ? 'unavailable' : 'failed';
 return Array.isArray(entry.items) && entry.items.length ? 'done' : 'empty';
}

/* What an Apple Music album or playlist header may say. Only values that are really known: the supplied title and
   subtitle, the loaded songs, and the total duration when the collection is complete and every song has a time. */
export function detailMeta(route, entry) {
 const ref = route && route.ref;
 const kind = ref && ref.kind === 'album' ? W.kindAlbum : ref && ref.kind === 'playlist' ? W.kindPlaylist : W.kindCollection;
 const title = route && typeof route.title === 'string' && route.title ? route.title : W.provider;
 const byline = route && typeof route.sub === 'string' ? route.sub : '';
 const done = !!(entry && entry.state === 'done');
 const songs = done ? entry.items.filter(it => it.kind === 'song') : [];
 const n = songs.length;
 const complete = done && entry.complete === true;
 const partial = done && !complete;
 let duration = 0, known = n > 0;
 for (const it of songs) {
  const ms = it.track && it.track.durationMs;
  if (!(ms > 0)) { known = false; break; }
  duration += ms;
 }
 const chips = [];
 if (n) chips.push(plural(n, 'song', 'songs') + (partial ? ' shown' : ''));
 if (complete && known) chips.push(fmtTotal(duration));
 const footer = complete && n ? plural(n, 'song', 'songs') + (known ? ' · ' + fmtTotal(duration) : '') : '';
 return {kind, title, byline, chips, footer, partial, complete, count: n, durationKnown: known};
}

/* The deterministic cover of an album or playlist detail: the same seed the card used, so the artwork matches. */
export const detailCover = route => ({cover: fallbackCover(String(route && route.title || '') + '\u0000' + String(route && route.sub || ''))});

/* The one Apple Music row the sidebar adds: only while an account is connected and the playlists read is on (or the
   browse state has not arrived yet). It carries the count only when a complete first page is loaded. */
export function sidebarAppleRow(snap) {
 if (!snap || !snap.on || !snap.connected) return null;
 if (snap.enabled !== null && snap.enabled !== undefined && snap.enabled.libraryPlaylists !== true) return null;
 const count = snap.state === 'done' && typeof snap.count === 'number' ? snap.count : null;
 return {id: APPLE_PLAYLISTS_ROW, title: W.sidebarShortcut, source: 'apple', shortcut: true, count};
}
