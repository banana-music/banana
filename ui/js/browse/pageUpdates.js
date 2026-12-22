// Choose which part of the current view to redraw, announce loading and restore focus.

import {appleArtistOf} from '../appleArtist.js';
import {SECTION_VIEWS, activeSection, cleanLibSection, libState, sectionsFor} from '../logic/appleLibrary.js';
import {BROWSE_LINES} from '../logic/appleText.js';
import {sameRef} from '../logic/appleWire.js';
import {focusView, route} from '../router.js';
import {$} from '../ui/dom.js';
import {renderView} from '../views/index.js';
import {AB, HOME_FEEDS, isSidebar} from './collections.js';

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
 if (route.name === 'appleArtist' && entry.view === 'artistSingles') return sameRef(appleArtistOf(route.id)?.singles, entry.detail) ? entry.key : null;
 if (route.name === 'liked' && !entry.detail && entry.view === 'favorites') return 'liked';
 return null;
}
export const repaintFor = entry => {
 const region = pageRegion(entry);
 if (!region) return;
 if (entry.state !== 'loading') AB.announced.delete(region);
 renderView({keepFocus: true});
};
/* The focus target of item i on a list page: a track row has the key itself, and so does a song card that can't play; any
   other card is reached by its first control (the open button), whose key is the item key plus a suffix. */
function itemTarget(v, i) {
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
