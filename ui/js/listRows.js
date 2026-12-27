import {BLOCK, keepLists, listOf, setRowDrawer} from './logic/rowWindow.js';
import {markPlaying} from './player/nowplaying.js';
import {paintRows} from './selection.js';
import {zoomFactor} from './shellZoom.js';
import {isMacPlatform} from './shortcuts.js';
import {store} from './state.js';
import {scheduleDemand} from './ui/artRegistry.js';
import {$, $$} from './ui/dom.js';

/* ---------- Long song tables ----------
   Only the rows near the window are in the page (logic/rowWindow.js). They are drawn this far before they come into sight, and
   go once they are KEEP further away, so small moves back and forth draw nothing. */
const AHEAD = 2000, KEEP = 1300;
// Keep a few more screens while moving so a quick reversal reuses the rows we just drew.
const SCROLL_KEEP = 3500, REST_MS = 500;
// Rows that stay in the page wherever the window is: the one with the keyboard, with an open menu, or being dragged.
const PINNED = '[aria-expanded="true"], tr.lifted, tr.dropping';

/* Told about rows that were just drawn, for what a part of the page adds to them (a drag dims the rows it carries). */
export const rowsDrawn = new Set();
const zoom = () => zoomFactor(store.settings.zoom) || 1;
const longTables = () => $$('#view .tt[data-long]').map(table => ({table, list: listOf(table)})).filter(x => x.list);

function pinnedRows(table) {
 const a = document.activeElement, els = [...table.querySelectorAll(PINNED)];
 if (a && table.contains(a)) els.push(a);
 return els.map(el => el.closest('tbody tr')).filter(Boolean).map(tr => +tr.dataset.i);
}
/* The space of the rows that are not drawn, above each block and below the last one. `gone` are the blocks about to go. */
function layGaps(table, list, gone = []) {
 const bodies = [...table.tBodies].filter(body => !gone.includes(body)), block = body => +body.dataset.block;
 bodies.forEach((body, k) => {
  const above = list.top(block(body)) - (k ? list.top(block(bodies[k - 1]) + 1) : 0);
  const below = k === bodies.length - 1 ? list.top(list.blocks) - list.top(block(body) + 1) : 0;
  for (const [name, px] of [['--gap', above], ['--rest', below]]) if (body.style.getPropertyValue(name) !== px + 'px') body.style.setProperty(name, px + 'px');
 });
}
/* Has exactly these blocks in the page. Blocks that stay keep their elements. The old ones go last: when something leaves #main,
   WebKit lays the page out once without it and before it sees new sizes. A page that is shorter then is pulled up. So on a Mac
   the new gaps are laid out first. */
function draw(table, list, want) {
 const have = new Map([...table.tBodies].map(body => [+body.dataset.block, body])), fresh = [];
 let before = table.tHead;
 for (const b of want) {
  let body = have.get(b);
  if (!body) { before.insertAdjacentHTML('afterend', list.blockHtml(b)); body = before.nextElementSibling; fresh.push(body); }
  have.delete(b);
  before = body;
 }
 const gone = [...have.values()];
 list.setDrawn(want);
 layGaps(table, list, gone);
 if (gone.length && isMacPlatform()) void table.offsetHeight;
 for (const body of gone) body.remove();
 if (fresh.length) dress(table, list, fresh);
}
/* What new rows need besides their HTML. */
function dress(table, list, bodies) {
 paintRows(bodies);
 measure(table, list, bodies);
 markPlaying();
 scheduleDemand();
 for (const told of rowsDrawn) told(bodies);
}
/* More rows came after the end of a long table: `spec` is what it lists now (logic/rowWindow.js). The rows that are there stay. */
export function growRows(table, spec) {
 const list = listOf(table), was = list.total, b = Math.floor((was - 1) / BLOCK);
 list.fill(spec);
 const last = [...table.tBodies].find(body => +body.dataset.block === b), to = Math.min(list.total, (b + 1) * BLOCK);
 if (last && to > was) { last.insertAdjacentHTML('beforeend', list.html(was, to)); dress(table, list, [last]); }
 layGaps(table, list);
 syncRows();
}
function measure(table, list, bodies) {
 const z = zoom();
 let news = false;
 for (const body of bodies) {
  const rows = body.rows;
  if (rows.length) news = list.measured(+body.dataset.block, (rows[rows.length - 1].getBoundingClientRect().bottom - rows[0].getBoundingClientRect().top) / z) || news;
 }
 if (news) { list.setDrawn(list.drawn); layGaps(table, list); }
}
/* Draws the rows the window is close to now, and lets the others go. */
export function syncRows() { syncWindow(KEEP); }
function syncWindow(keep) {
 const tables = longTables();
 for (const {table, list} of tables) {
  const z = zoom(), start = table.tHead.getBoundingClientRect().bottom, view = $('#main').getBoundingClientRect();
  const want = list.near((view.top - start) / z, (view.bottom - start) / z, AHEAD, keep, pinnedRows(table));
  if (want.join() !== list.drawn.join()) draw(table, list, want);
 }
 return tables.length;
}
/* The row that has the keyboard, before the page is drawn again. Its table can be a short one that is long afterwards. An Apple
   Music row is found again by its place (data-fk), any other by its song. */
export function rowInFocus() {
 const row = document.activeElement?.closest?.('.tt tbody tr'), table = row?.closest('.tt');
 if (!row) return null;
 const {fk, i, song} = row.dataset, apple = table.classList.contains('atable');
 return {ctx: listOf(table)?.ctx ?? table.dataset.ctx, apple, i: apple ? +fk?.slice(1) : +i, song};
}
/* A page was just drawn from HTML, which holds the blocks its lists had before. `focus` is the row that had the keyboard: its
   song can stand somewhere else now, and its row has to be there to take the keyboard again. */
export function settleRows(samePage, focus) {
 const tables = longTables();
 keepLists(tables.map(x => x.list.ctx));
 if (!tables.length) return;
 for (const {table, list} of tables) { layGaps(table, list); measure(table, list, table.tBodies); }
 // Another page still has to be scrolled to its own place.
 if (!samePage) { requestAnimationFrame(syncRows); return; }
 syncRows();
 const list = focus && tables.find(x => focus.ctx ? x.list.ctx === focus.ctx : focus.apple && x.table.classList.contains('atable'))?.list;
 if (!list) return;
 const same = list.rows[focus.i], row = same && (focus.apple || same.dataset.song === focus.song) ? same : list.rows.find(r => r.dataset.song === focus.song);
 if (row) showRow(row);
}
/* Has the row in the page and returns its element. The caller focuses it, which brings the window there. */
function showRow({list, i}) {
 const table = $$('#view .tt[data-long]').find(t => listOf(t) === list);
 if (!table) return null;
 const find = () => table.querySelector('tbody tr[data-i="' + i + '"]');
 if (!find()) draw(table, list, [...new Set([...list.drawn, ...list.around([i])])].sort((a, b) => a - b));
 return find();
}
export function initListRows() {
 setRowDrawer(showRow);
 let trim;
 $('#main').addEventListener('scroll', () => {
  if (!syncWindow(SCROLL_KEEP)) return;
  clearTimeout(trim);
  trim = setTimeout(syncRows, REST_MS);
 }, {passive: true});
 // Tab can reach a row that was kept out of sight: the rows after it are there before the next press.
 $('#view').addEventListener('focusin', e => { if (e.target.closest?.('.tt[data-long]')) syncRows(); });
 new ResizeObserver(syncRows).observe($('#main'));
}
