/* Pure model for Apple Music on Library and Liked songs: which source and section is on screen, what a collection
   header may say from the values Apple really sent, where Favorites stands, and the sidebar rows of the account's
   library playlists. No page state lives here. */
import {fallbackCover} from './color.js';
import {plural} from './util.js';
import {LIBRARY_LINES as W} from './appleText.js';
import {cleanGenre, cleanRef, genreFromSubtitle, isCatalogId, refKey, sameRef} from './appleWire.js';

export const LIB_SOURCES = ['pc', 'apple', 'soundcloud', 'spotify'];
export const LIB_SECTIONS = ['songs', 'albums', 'artists', 'playlists'];
export const LIKED_FILTERS = ['all', 'pc', 'apple', 'soundcloud', 'spotify'];
/* The signed-in SoundCloud account's sections. Its liked songs are on Liked songs. */
export const SC_LIB_SECTIONS = ['playlists', 'artists'];
const spotifySection = section => section === 'playlists' ? 'playlists' : 'likes';
export const SECTION_VIEWS = {songs: 'librarySongs', albums: 'libraryAlbums', artists: 'libraryArtists', playlists: 'libraryPlaylists'};
/* Sidebar rows of Apple Music library playlists carry this id prefix; they are never library playlists of their own. */
export const APPLE_ROW_PREFIX = 'apple:';

export const cleanLibSource = v => LIB_SOURCES.includes(v) ? v : 'pc';
export const cleanScSection = v => SC_LIB_SECTIONS.includes(v) ? v : SC_LIB_SECTIONS[0];
export const cleanLibSection = v => LIB_SECTIONS.includes(v) ? v : 'songs';
export const cleanLikedFilter = v => LIKED_FILTERS.includes(v) ? v : 'all';

/* The route shapes. A local Library keeps its old {name:'library'} shape; Apple adds the source and section. */
export function libRoute(source, section = 'songs') {
 if (source === 'spotify') return {name: 'library', source, section: spotifySection(section)};
 if (source === 'soundcloud') return {name: 'library', source, section: cleanScSection(section)};
 return source === 'apple' ? {name: 'library', source: 'apple', section: cleanLibSection(section)} : {name: 'library', source: 'pc'};
}
/* `list` names what Apple Music shows on Liked songs: the favorites, which the route leaves out, or the library. */
export function likedRoute(filter = 'all', list = 'favorites') {
 const f = cleanLikedFilter(filter);
 return {name: 'liked', filter: f, ...(f === 'apple' && list === 'library' ? {list} : {})};
}
export const showsLikedLibrary = r => !!(r && r.name === 'liked' && r.filter === 'apple' && r.list === 'library');
export function libState(route) {
 const source = route && route.name === 'library' ? cleanLibSource(route.source) : 'pc';
 if (source === 'spotify') return {source, section: spotifySection(route.section)};
 return {source, section: source === 'apple' ? cleanLibSection(route.section) : source === 'soundcloud' ? cleanScSection(route.section) : null};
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

/* Library headers: Apple's own meta.total when the host received one, else only the loaded count. With a verified
   cursor the loaded count is a lower bound ("100+ songs"); without one the wire cannot prove completeness, so the
   wording stays "100 songs loaded" and never claims a total. */
export function sectionMeta(section, entry) {
 if (!entry || entry.state !== 'done') return '';
 const n = Array.isArray(entry.items) ? entry.items.length : 0;
 if (!n) return '';
 const noun = section === 'songs' ? 'song' : section === 'playlists' ? 'playlist' : section === 'albums' ? 'album' : 'artist';
 const total = Number.isInteger(entry.total) && entry.total > 0 && entry.total <= 1000000 ? entry.total : null;
 if (total !== null) {
  const all = total.toLocaleString('en-US') + ' ' + (total === 1 ? noun : noun + 's');
  // A list that stopped before Apple's total (the bounded list cap, or a host page that came back trimmed without a
  // cursor) says how many of the total are loaded instead of claiming the total is loaded.
  if (entry.cursor === null && n < total) return n.toLocaleString('en-US') + ' of ' + all + ' loaded';
  return all;
 }
 const words = plural(n, noun, noun + 's');
 if (entry.cursor !== null && entry.cursor !== undefined) return words.replace(/^(\d+)/, '$1+');
 return words + ' loaded';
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
   subtitle, the loaded songs and the provider. The song count says "shown" unless Apple's total confirms it. The host can
   trim a page and drop its cursor to fit a frame. */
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
 const partial = done && (!!entry.cursor || entry.total !== n);
 if (n) chips.push(plural(n, 'song', 'songs') + (partial ? ' shown' : ''));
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
   cover: fallbackCover(it.title + '\u0000' + sub), art: typeof it.art === 'string' ? it.art : undefined, artToken: it.artToken,
   played: Number.isFinite(at) ? at : 0
  });
 }
 return out;
}
/* True when a route is the Apple playlist page of this sidebar row. */
export const appleRowOpen = (route, row) => !!(route && row && row.ref && route.name === 'appleList' && route.view === 'playlistTracks' && route.ref && refKey(route.ref) === refKey(row.ref));

/* ---------- Saved catalog playlists ----------
   A Banana-owned list of catalog Apple playlist metadata saved from a More menu, never an Apple library write and never
   a library playlist (those are already in the sidebar). Stored records keep only supplied metadata (title, subtitle,
   genre, count, time and Apple's stable catalog playlist id when the card carried one), never a host reference: host
   handles can repeat for a different resource after an app restart. A live catalog card loaded in this run supplies the
   reference. A record with a stable catalog id binds only to a live card with the same catalog id and matching
   title/subtitle; a record without one binds only to the exact reference already bound to it in this run, never by
   title/subtitle alone, so same-named playlists stay separate and a refresh cannot silently rebind a saved playlist. */
export const SAVED_APPLE_MAX = 100;
export const APPLE_SAVED_PREFIX = 'appleSaved:';
const SAVED_ID = /^appleSaved:\d{1,6}$/;
export const isSavedAppleId = id => typeof id === 'string' && SAVED_ID.test(id);
const savedText = (v, max) => typeof v === 'string' ? v.trim().slice(0, max) : '';
const isCatalogPlaylist = ref => !!ref && ref.namespace === 'catalog' && ref.kind === 'playlist';
export const savedCatalogId = rec => rec && isCatalogId(rec.catalogId) ? rec.catalogId : null;
const cardCatalogId = card => card && card.kind === 'card' && isCatalogPlaylist(card.ref) && isCatalogId(card.catalogId) ? card.catalogId : null;
export function cleanSavedApplePlaylists(list) {
 const out = [], ids = new Set();
 for (const raw of Array.isArray(list) ? list : []) {
  if (out.length >= SAVED_APPLE_MAX) break;
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) continue;
  if (typeof raw.id !== 'string' || !SAVED_ID.test(raw.id) || ids.has(raw.id)) continue;
  // New records carry catalog: true and no ref. Legacy records with a ref are accepted only when it names a catalog
  // playlist, and the ref is dropped rather than kept or reused.
  if (raw.ref !== undefined) {
   const legacy = cleanRef(raw.ref);
   if (!isCatalogPlaylist(legacy)) continue;
  } else if (raw.catalog !== true) continue;
  const title = savedText(raw.title, 200);
  if (!title) continue;
  const subtitle = savedText(raw.subtitle, 512) || null;
  const genre = cleanGenre(raw.genre) || genreFromSubtitle(subtitle);
  const trackCount = Number.isInteger(raw.trackCount) && raw.trackCount > 0 && raw.trackCount < 100000 ? raw.trackCount : null;
  const savedAt = Number.isFinite(raw.savedAt) ? raw.savedAt : 0;
  const catalogId = isCatalogId(raw.catalogId) ? raw.catalogId : null;
  ids.add(raw.id);
  const rec = {id: raw.id, title, subtitle, trackCount, savedAt, catalog: true};
  if (catalogId) rec.catalogId = catalogId;
  if (genre) rec.genre = genre;
  out.push(rec);
 }
 return out;
}
/* True when the supplied title and subtitle match a live catalog playlist card and, when the record carries a stable
   catalog id, the card names that same catalog playlist. */
export function savedMetaMatches(rec, card) {
 if (!rec || !card || card.kind !== 'card' || !isCatalogPlaylist(card.ref)) return false;
 if (rec.title !== card.title || (rec.subtitle || '') !== (card.subtitle || '')) return false;
 const stable = savedCatalogId(rec);
 return !stable || cardCatalogId(card) === stable;
}
function catalogCards(cards) {
 const out = [], seen = new Set();
 for (const card of Array.isArray(cards) ? cards : []) {
  if (!card || card.kind !== 'card' || !isCatalogPlaylist(card.ref)) continue;
  const ref = cleanRef(card.ref);
  if (!ref) continue;
  const key = refKey(ref);
  if (seen.has(key)) continue;
  seen.add(key);
  out.push({card, ref});
 }
 return out;
}
/* The live catalog card a saved record names, keeping the live card object itself so its owning feed can be found. A
   record with a stable catalog id binds only when a live card has that catalog id and matching title/subtitle; the
   reference already bound in this run wins when it is still among them, else the first live card with that identity.
   A record without a stable id binds only to the exact reference already bound in this run when its live card still
   matches, never by title/subtitle alone. */
export function resolveSavedCard(rec, runRef, cards) {
 if (!rec) return null;
 const live = catalogCards(cards);
 const exactRef = cleanRef(runRef);
 const stable = savedCatalogId(rec);
 if (stable) {
  const candidates = live.filter(({card}) => cardCatalogId(card) === stable && savedMetaMatches(rec, card));
  if (!candidates.length) return null;
  if (isCatalogPlaylist(exactRef)) {
   const exact = candidates.find(({ref}) => sameRef(ref, exactRef));
   if (exact) return {card: exact.card, ref: exact.ref, exact: true};
  }
  return {card: candidates[0].card, ref: candidates[0].ref, exact: false};
 }
 if (isCatalogPlaylist(exactRef)) {
  const exact = live.find(({card, ref}) => sameRef(ref, exactRef) && savedMetaMatches(rec, card));
  if (exact) return {card: exact.card, ref: exact.ref, exact: true};
 }
 return null;
}
/* The saved record for a card or collection route shown in a More menu, or null. Only catalog playlists can be saved.
   The exact reference bound to a record in this run names it first; otherwise a stable catalog id names the one record
   with that id and matching metadata. A metadata-only record not bound to this card is never guessed from its name. */
export function savedPlaylistFor(saved, item, runRefs = null, cards = []) {
 if (!Array.isArray(saved) || !item) return null;
 const ref = cleanRef(item.ref);
 if (!isCatalogPlaylist(ref)) return null;
 const live = catalogCards(cards);
 const liveCard = live.find(({ref: r}) => sameRef(r, ref));
 const catalogId = isCatalogId(item.catalogId) ? item.catalogId : (liveCard ? cardCatalogId(liveCard.card) : null);
 const card = {kind: 'card', ref, title: savedText(item.title, 200), subtitle: savedText(item.subtitle, 512) || null, trackCount: Number.isInteger(item.trackCount) ? item.trackCount : null};
 if (catalogId) card.catalogId = catalogId;
 for (const rec of saved) {
  const bound = runRefs && typeof runRefs.get === 'function' ? cleanRef(runRefs.get(rec.id)) : null;
  if (isCatalogPlaylist(bound) && sameRef(bound, ref) && savedMetaMatches(rec, card)) return rec;
 }
 if (catalogId) {
  const matches = saved.filter(rec => savedCatalogId(rec) === catalogId && savedMetaMatches(rec, card));
  if (matches.length === 1) return matches[0];
 }
 return null;
}
/* Sidebar rows for the saved records, using a live catalog card's current reference, art and supplied values when one
   matches. A record can also show the reference issued for it earlier in this run; it never fabricates one. */
export function savedAppleRows(saved, runRefs, cards, played) {
 const out = [];
 const live = catalogCards(cards);
 for (const rec of Array.isArray(saved) ? saved : []) {
  if (!rec || !rec.id) continue;
  const runRef = runRefs && typeof runRefs.get === 'function' ? cleanRef(runRefs.get(rec.id)) : null;
  const match = resolveSavedCard(rec, runRef, cards);
  const card = match ? match.card : null;
  const fallbackCard = {kind: 'card', ref: runRef, title: rec.title, subtitle: rec.subtitle};
  const stable = savedCatalogId(rec);
  if (stable) fallbackCard.catalogId = stable;
  // A live card with the same reference that did not match is a conflicting identity: never fall back to that handle.
  const conflict = isCatalogPlaylist(runRef) && live.some(({card: liveCard, ref}) => sameRef(ref, runRef) && !savedMetaMatches(rec, liveCard));
  const ref = match ? match.ref : (isCatalogPlaylist(runRef) && !conflict && savedMetaMatches(rec, fallbackCard) ? runRef : null);
  const title = (card && card.title) || rec.title;
  const sub = (card && card.subtitle) || rec.subtitle || '';
  const genre = (card && card.genre) || rec.genre;
  const trackCount = card && card.trackCount != null ? card.trackCount : rec.trackCount;
  const at = played && played.get(rec.id);
  const row = {
   id: rec.id, title, sub, source: 'apple', order: 1000 + out.length,
   trackCount: Number.isInteger(trackCount) && trackCount > 0 ? trackCount : null,
   cover: fallbackCover(title + '\u0000' + sub), art: card && typeof card.art === 'string' ? card.art : undefined, artToken: card ? card.artToken : undefined,
   played: Number.isFinite(at) ? at : 0
  };
  if (ref) row.ref = ref;
  if (genre) row.genre = genre;
  out.push(row);
 }
 return out;
}
