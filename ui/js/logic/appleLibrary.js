/* Pure model for Apple Music on Library and Liked songs: which source and section is on screen, what a collection
   header may say from the values Apple really sent, where Favorites stands, and the sidebar rows of the account's
   library playlists. No page state lives here. */
import {fallbackCover} from './color.js';
import {plural} from './util.js';
import {LIBRARY_LINES as W} from './appleText.js';
import {cleanGenre, cleanRef, genreFromSubtitle, refKey, sameRef} from './appleWire.js';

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
 const rawByline = route && typeof route.sub === 'string' ? route.sub : '';
 const suppliedGenre = cleanGenre(route && route.genre);
 const bylineGenre = genreFromSubtitle(rawByline);
 const genre = suppliedGenre || bylineGenre || '';
 // A raw `Apple Music: genre` subtitle becomes the genre chip, never a byline; real bylines like `Curated by ...` stay.
 const byline = bylineGenre ? '' : rawByline;
 const done = !!(entry && entry.state === 'done');
 const songs = done ? entry.items.filter(it => it.kind === 'song') : [];
 const n = songs.length;
 const chips = [];
 if (n) chips.push(plural(n, 'song', 'songs') + ' shown');
 if (genre) chips.push(genre);
 return {kind, title, byline, chips, genre, footer: '', partial: done, count: n};
}

/* The deterministic cover of an album or playlist detail: the same seed the card used, so the artwork matches. */
export const detailCover = route => ({cover: fallbackCover(String(route && route.title || '') + '\u0000' + String(route && route.sub || ''))});

/* ---------- Sidebar rows for Apple Music library playlists ----------
   Each playlist card of the account's libraryPlaylists read becomes one sidebar row, in Apple's order. A row is a view of
   the live account only: it is built again from the loaded cards on every change, never stored with the library or in the
   page's saved state. Its id names the host reference of this account generation. The placeholder cover uses the
   same seed as the Library card and the detail header, so all three draw the same picture until the real cover arrives.
   trackCount is kept only when Apple supplied it; a missing count stays unknown and is never made up. */
export const appleRowId = ref => APPLE_ROW_PREFIX + refKey(ref);
const rowCards = items => {
 const seen = new Set();
 return (Array.isArray(items) ? items : []).filter(it => {
  if (!it || it.kind !== 'card' || !it.ref || it.ref.kind !== 'playlist' || typeof it.title !== 'string' || !it.title) return false;
  const k = refKey(it.ref);
  return seen.has(k) ? false : !!seen.add(k);
 });
};
/* The twin key of every row, by reference: title, subtitle and its place among the rows that share both, in Apple's order.
   The host gives new references when the list is read again, and this is what still names the same playlist then. */
export function appleTwins(items) {
 const out = new Map(), n = new Map();
 for (const it of rowCards(items)) {
  const text = it.title + '\u0000' + (it.subtitle || '');
  n.set(text, (n.get(text) || 0) + 1);
  out.set(refKey(it.ref), text + '\u0000' + n.get(text));
 }
 return out;
}
/* played: reference key -> {at, twin}. A play belongs to the row with its reference; one whose reference is not in the list
   (a refresh replaced it) belongs to its twin. */
export function sidebarAppleRows(items, played) {
 const out = [], twins = appleTwins(items), moved = new Map();
 for (const [k, rec] of played || []) if (!twins.has(k)) moved.set(rec.twin, rec.at);
 for (const it of rowCards(items)) {
  const k = refKey(it.ref), own = played && played.get(k);
  const sub = typeof it.subtitle === 'string' ? it.subtitle : '';
  const at = own ? own.at : moved.get(twins.get(k));
  out.push({
   id: appleRowId(it.ref), title: it.title, sub, source: 'apple', ref: it.ref, order: out.length,
   trackCount: Number.isInteger(it.trackCount) && it.trackCount > 0 ? it.trackCount : null,
   cover: fallbackCover(it.title + '\u0000' + sub), art: typeof it.art === 'string' ? it.art : undefined,
   played: Number.isFinite(at) ? at : 0
  });
 }
 return out;
}
/* True when a route is the Apple playlist page of this sidebar row. */
export const appleRowOpen = (route, row) => !!(route && row && row.ref && route.name === 'appleList' && route.view === 'playlistTracks' && route.ref && refKey(route.ref) === refKey(row.ref));

/* ---------- Saved catalog playlists ----------
   A Banana-owned list of Apple playlist cards saved from a More menu, kept in the page's local saved state (never an
   Apple library write). A record keeps the typed opaque reference, supplied title/subtitle/genre and count, plus the time
   it was saved. Host handles can change on refresh, so a record re-links to a live loaded card by exact reference first,
   then by the stable supplied fields; handles stay opaque and are never constructed. */
export const SAVED_APPLE_MAX = 100;
export const APPLE_SAVED_PREFIX = 'appleSaved:';
const SAVED_ID = /^appleSaved:\d{1,6}$/;
export const isSavedAppleId = id => typeof id === 'string' && SAVED_ID.test(id);
const savedText = (v, max) => typeof v === 'string' ? v.trim().slice(0, max) : '';
export function cleanSavedApplePlaylists(list) {
 const out = [], ids = new Set();
 for (const raw of Array.isArray(list) ? list : []) {
  if (out.length >= SAVED_APPLE_MAX) break;
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) continue;
  if (typeof raw.id !== 'string' || !SAVED_ID.test(raw.id) || ids.has(raw.id)) continue;
  const ref = cleanRef(raw.ref);
  if (!ref || ref.kind !== 'playlist') continue;
  const title = savedText(raw.title, 200);
  if (!title) continue;
  const subtitle = savedText(raw.subtitle, 512) || null;
  const genre = cleanGenre(raw.genre) || genreFromSubtitle(subtitle);
  const trackCount = Number.isInteger(raw.trackCount) && raw.trackCount > 0 && raw.trackCount < 100000 ? raw.trackCount : null;
  const savedAt = Number.isFinite(raw.savedAt) ? raw.savedAt : 0;
  ids.add(raw.id);
  const rec = {id: raw.id, ref, title, subtitle, trackCount, savedAt};
  if (genre) rec.genre = genre;
  out.push(rec);
 }
 return out;
}
function savedMetaMatches(rec, card) {
 if (!rec || !card || card.kind !== 'card' || !card.ref || card.ref.kind !== 'playlist') return false;
 return rec.title === card.title && (rec.subtitle || '') === (card.subtitle || '');
}
export function savedCardMatch(rec, card) {
 if (!rec || !card || card.kind !== 'card' || !card.ref || card.ref.kind !== 'playlist') return false;
 if (sameRef(rec.ref, card.ref)) return true;
 return savedMetaMatches(rec, card);
}
/* The saved record for a playlist card or the collection route shown in a More menu, or null. */
export function savedPlaylistFor(saved, item) {
 if (!Array.isArray(saved) || !item) return null;
 const ref = cleanRef(item.ref);
 if (ref && ref.kind === 'playlist') {
  for (const rec of saved) if (sameRef(rec.ref, ref)) return rec;
 }
 const card = {kind: 'card', ref: ref || null, title: savedText(item.title, 200), subtitle: savedText(item.subtitle, 512) || null, trackCount: Number.isInteger(item.trackCount) ? item.trackCount : null};
 for (const rec of saved) if (savedMetaMatches(rec, card)) return rec;
 return null;
}
/* Sidebar rows for the saved records, using a live loaded card's current reference, art and supplied values when one
   matches by reference or stable fields. */
export function savedAppleRows(saved, cards, played) {
 const live = (Array.isArray(cards) ? cards : []).filter(c => c && c.kind === 'card' && c.ref && c.ref.kind === 'playlist');
 const out = [];
 for (const rec of Array.isArray(saved) ? saved : []) {
  if (!rec || !rec.ref) continue;
  const card = live.find(c => savedCardMatch(rec, c)) || null;
  const ref = card ? cleanRef(card.ref) || rec.ref : rec.ref;
  const title = (card && card.title) || rec.title;
  const sub = (card && card.subtitle) || rec.subtitle || '';
  const genre = (card && card.genre) || rec.genre;
  const trackCount = card && card.trackCount != null ? card.trackCount : rec.trackCount;
  const at = played && played.get(rec.id);
  const row = {
   id: rec.id, title, sub, source: 'apple', ref, order: 1000 + out.length,
   trackCount: Number.isInteger(trackCount) && trackCount > 0 ? trackCount : null,
   cover: fallbackCover(title + '\u0000' + sub), art: card && typeof card.art === 'string' ? card.art : undefined,
   played: Number.isFinite(at) ? at : 0
  };
  if (genre) row.genre = genre;
  out.push(row);
 }
 return out;
}
