import {takeRows} from './logic/rowWindow.js';
import {markPlaying} from './player/nowplaying.js';
import {route} from './router.js';
import {afterRender as selectionAfterRender} from './selection.js';
import {scheduleDemand} from './ui/artRegistry.js';
import {$, $$} from './ui/dom.js';

// Rows are added while the end of what is drawn is still this far below the window, or this close to the focused row.
const AHEAD_PX = 2000, AHEAD_ROWS = 20;

function grow(table, all = false) {
 const more = takeRows(table.dataset.ctx, all);
 if (!more) return false;
 table.tBodies[0].insertAdjacentHTML('beforeend', more.html);
 if (more.done) table.removeAttribute('data-more');
 return true;
}
function afterGrow() { markPlaying(); scheduleDemand(); selectionAfterRender(route); }
/* Select all, End, type-to-jump and a reorder drag work on the whole list. */
export function drawAllRows() {
 let grew = false;
 for (const table of $$('#view .tt[data-more]')) grew = grow(table, true) || grew;
 if (grew) afterGrow();
}
function onScroll() {
 const main = $('#main');
 let grew = false;
 for (const table of $$('#view .tt[data-more]')) {
  if (table.getBoundingClientRect().bottom - main.getBoundingClientRect().bottom < AHEAD_PX) grew = grow(table) || grew;
 }
 if (grew) afterGrow();
}
// The keyboard reaches the end without a scroll event first: more rows are there before the next arrow press.
function onFocus(e) {
 const row = e.target.closest ? e.target.closest('.tt[data-more] tbody tr') : null;
 if (!row) return;
 const table = row.closest('.tt');
 if (row.parentElement.children.length - +row.dataset.i <= AHEAD_ROWS && grow(table)) afterGrow();
}
export function initListRows() {
 $('#main').addEventListener('scroll', onScroll, {passive: true});
 $('#view').addEventListener('focusin', onFocus);
}
