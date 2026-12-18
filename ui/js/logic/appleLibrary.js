/* Pure model for Apple Music on Library and Liked songs: which source and section is on screen, what a collection
   header may say from the values Apple really sent, where Favorites stands, and the sidebar rows of the account's
   library playlists. No page state lives here. */
import {fallbackCover} from './color.js';
import {plural} from './util.js';
import {LIBRARY_LINES as W} from './appleText.js';
import {refKey} from './appleWire.js';

export const LIB_SOURCES = ['pc', 'apple'];
export const LIB_SECTIONS = ['songs', 'albums', 'artists', 'playlists'];
export const LIKED_FILTERS = ['all', 'pc', 'apple'];
export const SECTION_VIEWS = {songs: 'librarySongs', albums: 'libraryAlbums', artists: 'libraryArtists', playlists: 'libraryPlaylists'};
/* Sidebar rows of Apple Music library playlists carry this id prefix; they are never library playlists of their own. */
export const APPLE_ROW_PREFIX = 'apple:';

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

/* Counts in the page header, from loaded items only. The wire cannot prove a page whole, so the wording stays bounded. */
export function sectionMeta(section, entry) {
 if (!entry || entry.state !== 'done') return '';
 const n = Array.isArray(entry.items) ? entry.items.length : 0;
 if (!n) return '';
 const noun = section === 'songs' ? 'song' : section === 'playlists' ? 'playlist' : section === 'albums' ? 'album' : 'artist';
 return plural(n, noun, noun + 's') + ' shown';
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
   subtitle, the loaded songs and the provider. Totals and completion wording wait for a wire that distinguishes
   exhaustion from host trimming and the UI list cap, so the song count is always marked as what is shown. */
export function detailMeta(route, entry) {
 const ref = route && route.ref;
 const kind = ref && ref.kind === 'album' ? W.kindAlbum : ref && ref.kind === 'playlist' ? W.kindPlaylist : W.kindCollection;
 const title = route && typeof route.title === 'string' && route.title ? route.title : W.provider;
 const byline = route && typeof route.sub === 'string' ? route.sub : '';
 const done = !!(entry && entry.state === 'done');
 const songs = done ? entry.items.filter(it => it.kind === 'song') : [];
 const n = songs.length;
 const chips = [];
 if (n) chips.push(plural(n, 'song', 'songs') + ' shown');
 return {kind, title, byline, chips, footer: '', partial: done, count: n};
}

/* The deterministic cover of an album or playlist detail: the same seed the card used, so the artwork matches. */
export const detailCover = route => ({cover: fallbackCover(String(route && route.title || '') + '\u0000' + String(route && route.sub || ''))});

/* ---------- Sidebar rows for Apple Music library playlists ----------
   Each playlist card of the account's libraryPlaylists read becomes one sidebar row, in Apple's order. A row is a view of
   the live account only: it is built again from the loaded cards on every change, never stored with the library or in the
   page's saved state. Its id names the host reference of this account generation; its played key (title and subtitle)
   survives a refreshed reference within the same run so Recently played keeps its order. The placeholder cover uses the
   same seed as the Library card and the detail header, so all three draw the same picture until the real cover arrives.
   trackCount is kept only when Apple supplied it; a missing count stays unknown and is never made up. */
export const appleRowId = ref => APPLE_ROW_PREFIX + refKey(ref);
export const applePlayedKey = card => String(card && card.title || '') + '\u0000' + String(card && card.subtitle || '');
export function sidebarAppleRows(items, played) {
 const out = [], seen = new Set();
 for (const it of Array.isArray(items) ? items : []) {
  if (!it || it.kind !== 'card' || !it.ref || it.ref.kind !== 'playlist' || typeof it.title !== 'string' || !it.title) continue;
  const id = appleRowId(it.ref);
  if (seen.has(id)) continue;
  seen.add(id);
  const sub = typeof it.subtitle === 'string' ? it.subtitle : '';
  const at = played && typeof played.get === 'function' ? played.get(applePlayedKey(it)) : undefined;
  out.push({
   id, title: it.title, sub, source: 'apple', ref: it.ref, order: out.length,
   trackCount: Number.isInteger(it.trackCount) && it.trackCount > 0 ? it.trackCount : null,
   cover: fallbackCover(it.title + '\u0000' + sub), art: typeof it.art === 'string' ? it.art : undefined,
   played: Number.isFinite(at) ? at : 0
  });
 }
 return out;
}
/* True when a route is the Apple playlist page of this sidebar row. */
export const appleRowOpen = (route, row) => !!(route && row && row.ref && route.name === 'appleList' && route.view === 'playlistTracks' && route.ref && refKey(route.ref) === refKey(row.ref));
