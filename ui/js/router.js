import {APPLE_ID} from './logic/clean.js';
import {Lib, album, artist} from './state.js';
import {$} from './ui/dom.js';
import {renderView} from './views/index.js';

/* ---------- Navigation (in-app history; the URL never changes) ---------- */
export let route = {name: 'home'};
export const backStack = [], fwdStack = [];
export function go(r, opts = {}) {
 if (JSON.stringify(r) === JSON.stringify(route)) { $('#main').scrollTo({top: 0}); return; }
 if (!opts.replace) { backStack.push({route, scroll: $('#main').scrollTop}); fwdStack.length = 0; }
 route = r; renderView(); $('#main').scrollTop = 0;
 if (opts.focus !== false) focusView();
}
export function back() { const e = backStack.pop(); if (!e) return; fwdStack.push({route, scroll: $('#main').scrollTop}); route = e.route; renderView(); $('#main').scrollTop = e.scroll; focusView(); }
export function fwd() { const e = fwdStack.pop(); if (!e) return; backStack.push({route, scroll: $('#main').scrollTop}); route = e.route; renderView(); $('#main').scrollTop = e.scroll; focusView(); }
export function focusView() { const h = $('#view h1'); if (h) { h.tabIndex = -1; h.focus({preventScroll: true}); } }

export function routeValid(r) {
 if (!r || r.id === undefined) return true;
 if (r.name === 'album') return !!album(r.id);
 if (r.name === 'artist') return !!artist(r.id);
 if (r.name === 'playlist') return Lib.playlists.has(r.id);
 // An Apple Music artist is the host's to answer for: the page keeps the route and draws what that artist's entry has.
 if (r.name === 'appleArtist') return typeof r.id === 'string' && APPLE_ID.test(r.id);
 return true;
}
export function setRoute(r) { route = r; }
