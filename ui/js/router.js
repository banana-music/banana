import {listRouteValid, refreshLiked} from './appleBrowse.js';
import {showsLikedLibrary} from './logic/appleLibrary.js';
import {APPLE_ID} from './logic/clean.js';
import {rowDepths, useRowDepths} from './logic/rowWindow.js';
import {isSpotifyId} from './logic/spotify.js';
import {scSetLink, scUserLink} from './soundcloud.js';
import {Lib, album, artist} from './state.js';
import {$} from './ui/dom.js';
import {renderView} from './views/index.js';

/* ---------- Navigation (in-app history; the URL never changes) ---------- */
export let route = {name: 'home'};
export const backStack = [], fwdStack = [];
/* The data-fk key of the focused control in the view, so Back can put focus on the card or link that opened the page. */
function activeKey() {
 const a = document.activeElement, v = $('#view');
 if (!a || !a.dataset || typeof v.contains !== 'function' || !v.contains(a)) return null;
 return a.dataset.fk || null;
}
/* Before the view of `next` is drawn: coming to the Favorites on Liked songs, also from its Library list, reads them again. */
const showsFavorites = r => r.name === 'liked' && !showsLikedLibrary(r);
function arrive(next) { if (showsFavorites(next) && !showsFavorites(route)) refreshLiked(); }
/* Full screen covers the pages, so it closes when the listener goes to one (it registers here). */
var leaving; // var, and no value: full screen registers while the modules that import each other are still loading
export function onLeavingForPage(f) { leaving = f; }
export function go(r, opts = {}) {
 if (!opts.replace && leaving) leaving();
 if (JSON.stringify(r) === JSON.stringify(route)) { $('#main').scrollTo({top: 0}); return; }
 if (!opts.replace) { backStack.push({route, scroll: $('#main').scrollTop, focus: activeKey(), rows: rowDepths()}); fwdStack.length = 0; }
 useRowDepths();
 arrive(r); route = r; renderView(); $('#main').scrollTop = 0;
 if (opts.focus !== false) focusView();
}
export function back() { const e = backStack.pop(); if (!e) return; fwdStack.push({route, scroll: $('#main').scrollTop, focus: activeKey(), rows: rowDepths()}); useRowDepths(e.rows); arrive(e.route); route = e.route; renderView({now: true}); $('#main').scrollTop = e.scroll; focusBack(e.focus); }
export function fwd() { const e = fwdStack.pop(); if (!e) return; backStack.push({route, scroll: $('#main').scrollTop, focus: activeKey(), rows: rowDepths()}); useRowDepths(e.rows); arrive(e.route); route = e.route; renderView({now: true}); $('#main').scrollTop = e.scroll; focusBack(e.focus); }
export function focusView() { const h = $('#view h1'); if (h) { h.tabIndex = -1; h.focus({preventScroll: true}); } }
/* Back and Forward return focus to the control that left the page when it is still drawn, else to the page heading. */
function focusBack(fk) {
 const v = $('#view');
 const el = fk && typeof v.querySelector === 'function' ? v.querySelector('[data-fk="' + CSS.escape(fk) + '"]') : null;
 if (el && typeof el.focus === 'function') el.focus({preventScroll: true}); else focusView();
}

export function routeValid(r) {
 // An Apple Music list belongs to the account generation that opened it.
 if (r && r.name === 'appleList') return listRouteValid(r);
 if (!r || r.id === undefined) return true;
 if (r.name === 'album') return !!album(r.id);
 if (r.name === 'artist') return !!artist(r.id);
 if (r.name === 'playlist') return Lib.playlists.has(r.id);
 // An Apple Music artist is the host's to answer for: the page keeps the route and draws what that artist's entry has.
 if (r.name === 'appleArtist') return typeof r.id === 'string' && APPLE_ID.test(r.id);
 if (r.name === 'scArtist') return !!scUserLink(r.id);
 if (r.name === 'scCollection') return !!scSetLink(r.id);
 if (r.name === 'scShelf') return ['recent', 'feed', 'forYou', 'likes', 'more', 'trending'].includes(r.id);
 if (r.name === 'spotifyArtist' || r.name === 'spotifyAlbum' || r.name === 'spotifyPlaylist') return isSpotifyId(r.id);
 return true;
}
export function setRoute(r) { route = r; }
