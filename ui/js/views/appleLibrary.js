import {appleConnected, appleOn} from '../apple.js';
import {AB, announceLoading, browseSupported, colOf, ensureCol, ensureLiked, ensureLibrary, reg, viewOn} from '../appleBrowse.js';
import {SECTION_VIEWS, activeSection, cleanLibSection, favoritesState, sectionsFor, sectionLabel, sectionMeta} from '../logic/appleLibrary.js';
import {BROWSE_LINES as W, LIBRARY_LINES as L} from '../logic/appleText.js';
import {fallbackCover} from '../logic/color.js';
import {artHtml} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {appleConnectLineHtml, appleGridHtml, appleMoreHtml, applePlaylistCard, appleTableHtml, failureHtml, skeletonCards, skeletonRows} from './appleBrowse.js';
import {circleCols, overflowBtn, shelfCols} from './shared.js';

/* ---------- Apple Music on Library and Liked songs ----------
   Every Apple row, card and heading here is drawn from the live browse entries in appleBrowse.js; nothing is stored in
   the local library or in saved state. Controls carry data-ai (the registry token) and data-fk (the key that brings focus
   back after a redraw). The local On this PC view keeps its old markup in library.js; this file adds the Apple side and
   the small source/section/filter bars both views share. */

const EMPTY = {songs: L.emptySongs, albums: L.emptyAlbums, artists: L.emptyArtists, playlists: L.emptyPlaylists};

export function sourceTabsHtml(source, shown = ['pc', 'apple']) {
 return '<div class="srctabs" role="group" aria-label="' + esc(L.sourceLabel) + '">' + shown.map(s =>
  '<button class="srctab" data-act="libSource" data-source="' + s + '" data-fk="lib:src:' + s + '" aria-pressed="' + (source === s) + '">' + esc(L.sources[s]) + '</button>').join('') + '</div>';
}
export function sectionTabsHtml(section, sections, label = L.sectionLabel) {
 return '<div class="pilltabs" role="group" aria-label="' + esc(label) + '">' + sections.map(s =>
  '<button class="pilltab" data-act="libSection" data-section="' + s + '" data-fk="lib:sec:' + s + '" aria-pressed="' + (section === s) + '">' + esc(sectionLabel(s)) + '</button>').join('') + '</div>';
}
export function likedFilterHtml(filter, shown = ['pc', 'apple']) {
 return '<div class="pilltabs" role="group" aria-label="' + esc(L.filterLabel) + '">' + ['all', ...shown].map(f =>
  '<button class="pilltab" data-act="likedFilter" data-filter="' + f + '" data-fk="liked:f:' + f + '" aria-pressed="' + (filter === f) + '">' + esc(L.filters[f]) + '</button>').join('') + '</div>';
}

/* What Apple Music shows on Liked songs: the favorites or the songs of the library. */
export function likedListHtml(list) {
 return '<div class="pilltabs" role="group" aria-label="' + esc(L.listLabel) + '">' + ['favorites', 'library'].map(l =>
  '<button class="pilltab" data-act="likedList" data-show="' + l + '" data-fk="liked:l:' + l + '" aria-pressed="' + (list === l) + '">' + esc(L.lists[l]) + '</button>').join('') + '</div>';
}

/* The sections the host advertises for this account; empty until an appleBrowseState has arrived. */
export const appleSections = () => sectionsFor(AB.enabled);
export function activeLibSection(route, sections) {
 return activeSection(cleanLibSection(route && route.section), sections);
}
/* Count line for the page header, from loaded items only; empty while the section is loading or failed. */
export function appleLibraryMeta(route) {
 if (!appleOn() || !appleConnected() || !AB.enabled) return '';
 const secs = sectionsFor(AB.enabled);
 if (!secs.length) return '';
 const sec = activeSection(cleanLibSection(route && route.section), secs);
 return sectionMeta(sec, colOf(SECTION_VIEWS[sec]));
}

function loadingHtml(section) {
 if (section === 'playlists') return '<div class="plcards" aria-hidden="true">' + Array.from({length: 6}, () => '<div class="plskel"></div>').join('') + '</div>';
 if (section === 'songs') return skeletonRows(8);
 return '<div class="shelf" data-cols="' + shelfCols + '" aria-hidden="true">' + skeletonCards(shelfCols * 2) + '</div>';
}

const artistSeed = it => (it.title || '') + '\u0000' + (it.subtitle || '');
const artistCoverOf = it => ({cover: ['avatar', ...fallbackCover(artistSeed(it)).slice(1)], art: it.art, token: it.artToken});
/* Library artists are circles, never square album cards; Apple's real avatar is used when supplied and the deterministic
   placeholder stays as fallback. A library artist opens its albums list when the host advertises artistAlbums; without
   that verified read it stays plain artwork with no button that would do nothing. */
function artistCirclesHtml(entry) {
 const cards = entry.items.filter(it => it.kind === 'card' && it.ref.kind === 'artist');
 if (!cards.length) return '';
 const albumsOn = viewOn('artistAlbums');
 return '<div class="shelf" data-cols="' + circleCols + '">' + cards.map((it, i) => {
  const label = esc(it.title);
  const openable = albumsOn && it.ref.kind === 'artist';
  const art = artHtml(artistCoverOf(it));
  const open = openable
   ? '<button class="open" data-act="appleOpen" data-ai="' + reg({item: it, entry}) + '" data-fk="i' + i + ':o" aria-label="Open ' + label + '">' + art + '</button>'
   : '<span class="open">' + art + '</span>';
  // Only an artist whose page can open gets More; a plain circle keeps no button that would do nothing.
  const more = openable ? overflowBtn(it.title, 'cardmore') : '';
  return '<div class="circ" data-fk="i' + i + '">' + open + '<span class="t ellipsis">' + label + '</span>' + more + '</div>';
 }).join('') + '</div>';
}

/* The Apple Music side of Library: signed out, waiting for the browse state, unavailable, loading, failed, empty or
   the chosen section's rows. The page header and the source/section controls are built by library.js. */
export function appleLibraryBody(route) {
 if (!appleOn()) return '';
 if (!appleConnected()) return appleConnectLineHtml();
 if (!AB.enabled) {
  if (!browseSupported()) return '<div class="amsg"><p>' + esc(L.libraryUnavailable) + '</p></div>';
  announceLoading('lib:views');
  return '<div aria-busy="true">' + skeletonRows(8) + '</div>';
 }
 const secs = sectionsFor(AB.enabled);
 if (!secs.length) return '<div class="amsg"><p>' + esc(L.libraryUnavailable) + '</p></div>';
 const sec = activeSection(cleanLibSection(route && route.section), secs);
 const view = SECTION_VIEWS[sec];
 if (!viewOn(view)) return '<div class="amsg"><p>' + esc(L.libraryUnavailable) + '</p></div>';
 ensureLibrary('apple', sec);
 const e = colOf(view);
 if (!e || e.state === 'idle' || e.state === 'loading') { announceLoading('lib:' + view); return '<div aria-busy="true">' + loadingHtml(sec) + '</div>'; }
 if (e.state === 'failed') return failureHtml([e], W.listFailed(sectionLabel(sec)));
 if (!e.items.length) return '<div class="empty"><p>' + esc(EMPTY[sec]) + '</p></div>';
 if (sec === 'artists') { const circles = artistCirclesHtml(e); return circles ? circles + appleMoreHtml(e, sectionLabel(sec)) : '<div class="empty"><p>' + esc(EMPTY.artists) + '</p></div>'; }
 let out;
 // The hearts of the rows also show Apple's favorites, so that list is read once, behind the first songs.
 if (sec === 'songs') ensureCol('favorites');
 if (sec === 'songs') out = appleTableHtml(e, sectionLabel(sec), L.provider + ' ' + sectionLabel(sec), {counted: true});
 else if (sec === 'playlists') out = '<div class="plcards">' + e.items.map((it, i) => applePlaylistCard(it, e, 'i' + i)).join('') + '</div>';
 else out = appleGridHtml(e);
 return out + appleMoreHtml(e, sectionLabel(sec));
}

/* ---------- Liked songs: Apple Music Favorites ---------- */
export function favoritesInfo() {
 const entry = colOf('favorites');
 return {state: favoritesState({appleOn: appleOn(), connected: appleConnected(), enabled: AB.enabled, entry, supported: browseSupported()}), entry};
}
export function appleFavoritesMeta() {
 const {state, entry} = favoritesInfo();
 if (state !== 'done' || !entry) return '';
 return sectionMeta('songs', entry);
}
/* Play and Shuffle for the Apple Music list on Liked songs or its group under All, through the same Apple queue path as Home. */
export function appleListActionButtons(entry, group = false, title = L.favorites) {
 if (!entry || entry.state !== 'done' || !entry.items.some(it => it.kind === 'song' && it.availability === 'playable')) return '';
 const x = reg({entry, title});
 if (group) return '<button class="linkbtn" data-act="appleListPlay" data-ai="' + x + '" data-fk="liked:g:apple:play">' + esc(L.playLoaded) + '</button><button class="linkbtn" data-act="appleListShuffle" data-ai="' + x + '" data-fk="liked:g:apple:shuffle">' + esc(L.shuffleLoaded) + '</button>';
 return '<button class="btn primary" data-act="appleListPlay" data-ai="' + x + '" data-fk="liked:top:play">' + icon('play') + esc(L.playLoaded) + '</button><button class="btn ghost" data-act="appleListShuffle" data-ai="' + x + '" data-fk="liked:top:shuffle">' + icon('shuffle') + esc(L.shuffleLoaded) + '</button>';
}
/* The Favorites rows, or the state that stands in for them. Unavailable is a settled state with no Retry button: the
   host found no favorites list, so asking again would not help. These rows are read from Apple, so they carry no local
   Banana hearts. `skip` leaves out rows that the page already shows elsewhere. */
export function appleFavoritesBody(skip) {
 ensureLiked('all');
 const {state, entry} = favoritesInfo();
 if (state === 'off') return '';
 if (state === 'signedOut') return appleConnectLineHtml();
 if (state === 'unavailable') return '<div class="amsg"><p>' + esc(L.favoritesUnavailable) + '</p></div>';
 if (state === 'loading') { announceLoading('liked'); return '<div aria-busy="true">' + skeletonRows(5) + '</div>'; }
 if (state === 'failed') return failureHtml([entry], L.favoritesFailed);
 if (state === 'empty') return '<p class="scmsg">' + esc(L.favoritesEmpty) + '</p>';
 const shown = !skip || entry.items.some(it => it.kind === 'song' && !skip(it));
 return (shown ? appleTableHtml(entry, L.favorites, L.favorites, {hearts: false, skip, counted: !skip}) : '<p class="scmsg">' + esc(L.favoritesAllAbove) + '</p>') + appleMoreHtml(entry, L.favorites);
}
