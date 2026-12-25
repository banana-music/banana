/* The one rule for every menu: an item stays out when the same thing is visible and clickable right where the menu was opened.
   It is read from the page at that moment, so a column the window is too narrow for, or a name without a page, keeps its item. */

import {$$} from './ui/dom.js';

/* The row or card a menu belongs to. The cover of the playing song goes with the title beside it. */
const PLACE = '.tt tbody tr, .findRow, .toprow, .findCard, .card, #barNow, #np .nptitle, #fs .fs-ti';
const BESIDE = [['#np .bigart', '#np .nptitle'], ['#fs .fs-art', '#fs .fs-ti']];
const HEART = '.heart';
const ARTIST = '.textlink[data-route="artist"], .textlink[data-route="appleArtist"], .textlink[data-route="spotifyArtist"], .textlink[data-route="scArtist"]';
const ALBUM = '[data-act="go"][data-route="album"], [data-act="appleAlbum"]';

const visible = el => typeof el.getClientRects !== 'function' || el.getClientRects().length > 0;
const placeOf = el => {
 if (!el || typeof el.closest !== 'function') return null;
 const beside = BESIDE.find(([cover]) => el.closest(cover));
 return beside ? $$(beside[1])[0] || null : el.closest(PLACE) || el;
};
export function shownWhere(el) {
 const place = placeOf(el);
 const has = selector => !!place && typeof place.querySelectorAll === 'function' && [...place.querySelectorAll(selector)].some(visible);
 return {heart: has(HEART), artist: has(ARTIST), album: has(ALBUM)};
}
