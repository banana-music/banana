// Choose which part of the current view to redraw, announce loading and restore focus.

import {drawHearts} from '../actions.js';
import {appleArtistOf} from '../appleArtist.js';
import {drawBar} from '../batch.js';
import {SECTION_VIEWS, activeSection, cleanLibSection, libState, sectionsFor} from '../logic/appleLibrary.js';
import {BROWSE_LINES} from '../logic/appleText.js';
import {sameRef} from '../logic/appleWire.js';
import {sortStateOf} from '../logic/listTools.js';
import {listOf, rowElement} from '../logic/rowWindow.js';
import {focusView, route} from '../router.js';
import {store} from '../state.js';
import {$} from '../ui/dom.js';
import {renderView} from '../views/index.js';
import {AB, HOME_FEEDS, isSidebar, likedLibraryOn} from './collections.js';

/* ---------- Page announcements: one polite region outside the view, so a redraw never reads the page again ---------- */
export function announce(text) {
 const el = $('#announce');
 if (!el) return;
 // The same words twice in a row would not be read again: a trailing no-break space makes them new.
 el.textContent = el.textContent === text ? text + '\u00a0' : text;
}
/* "Loading Apple Music" is said once per region until that region has loaded or failed. */
export function announceLoading(region) {
 if (AB.announced.has(region)) return;
 AB.announced.add(region);
 announce(BROWSE_LINES.loading);
}

/* The live region an entry settles on, when the page on screen is the one showing it; null for any other entry. */
export function pageRegion(entry) {
 if (route.name === 'search' && (entry.view === 'search' || entry.view === 'genres' || isSidebar(entry))) return 'search';
 if (route.name === 'home' && (HOME_FEEDS.includes(entry.key) || entry.key === 'genres')) return 'home';
 if (route.name === 'appleList' && route.id === entry.key) return entry.key;
 if (route.name === 'library') {
  const st = libState(route);
  if (st.source !== 'apple' || entry.detail) return null;
  const sec = activeSection(cleanLibSection(route.section), sectionsFor(AB.enabled));
  return SECTION_VIEWS[sec] === entry.view ? 'lib:' + entry.key : null;
 }
 if (route.name === 'liked' && !entry.detail) {
  if (likedLibraryOn()) return entry.view === 'librarySongs' ? 'lib:' + entry.key : null;
  return entry.view === 'favorites' ? 'liked' : null;
 }
 if (route.name === 'appleArtist' && entry.view === 'artistSingles') return sameRef(appleArtistOf(route.id)?.singles, entry.detail) ? entry.key : null;
 if (route.name === 'appleArtist' && entry.view === 'artistAppearsOn') return sameRef(appleArtistOf(route.id)?.appearsOn, entry.detail) ? entry.key : null;
 return null;
}
export const repaintFor = entry => {
 const region = pageRegion(entry);
 if (!region) return;
 if (entry.state !== 'loading') AB.announced.delete(region);
 renderView({keepFocus: true});
};
/* Which songs are favorites at Apple is known, or no longer. The selection bar says Like or Unlike by the same rule. */
export function favoritesChanged() { drawHearts(); drawBar(); }
/* The end of the list on screen is close: the listener has scrolled there, or the list is shorter than the window. A filter shows
   few rows, and a sorted list puts new songs anywhere, so its end would stay close. Neither is a reason to read a whole library,
   so the button stays the way on then. */
const NEAR_END_PX = 1500;
export function nearListEnd(entry) {
 if (!pageRegion(entry) || $('#view .listq')?.value || sortStateOf(store.listSort, entry.key).key) return false;
 const main = $('#main'), end = $('#view .amore');
 return !!(main && end && main.clientHeight && end.getBoundingClientRect().top - main.getBoundingClientRect().bottom < NEAR_END_PX);
}
/* The focus target of item i on a list page: a track row has the key itself, and so does a song card that can't play; any
   other card is reached by its first control (the open button), whose key is the item key plus a suffix. */
function itemTarget(v, i) {
 const long = listOf(v.querySelector('.atable'))?.rows[i];
 if (long) return rowElement(long);
 return v.querySelector('[data-fk="i' + i + '"]') || v.querySelector('[data-fk^="i' + i + ':"]');
}
/* After Load more, the first new item takes focus. When nothing was added the button is gone, so focus goes to the last
   item, or to the page heading: never to the page body. */
export function focusRow(entry) {
 const from = entry.focusFrom;
 entry.focusFrom = -1;
 if (!pageRegion(entry)) return;
 const v = $('#view'); if (!v || typeof v.querySelector !== 'function') return;
 let el = from >= 0 ? itemTarget(v, from) : null;
 if (!el) {
  const a = document.activeElement;
  if (a && a !== document.body) return;
  el = entry.items.length ? itemTarget(v, entry.items.length - 1) : null;
 }
 if (el && typeof el.focus === 'function') el.focus({preventScroll: false}); else focusView();
}
