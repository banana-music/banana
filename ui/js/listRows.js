import {listOf, setRowDrawer} from './logic/rowWindow.js';
import {markPlaying} from './player/nowplaying.js';
import {paintRows} from './selection.js';
import {zoomFactor} from './shellZoom.js';
import {store} from './state.js';
import {scheduleDemand} from './ui/artRegistry.js';
import {$, $$} from './ui/dom.js';

/* ---------- Long song tables ----------
   Only the rows near the window are in the page (logic/rowWindow.js). They are drawn this far before they come into sight, and
   go once they are KEEP further away, so small moves back and forth draw nothing. */
const AHEAD = 2000, KEEP = 1300;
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
/* The space of the rows that are not drawn, above each block and below the last one. */
function layGaps(table, list) {
 const bodies = [...table.tBodies], block = body => +body.dataset.block;
 bodies.forEach((body, k) => {
  const above = list.top(block(body)) - (k ? list.top(block(bodies[k - 1]) + 1) : 0);
  const below = k === bodies.length - 1 ? list.top(list.blocks) - list.top(block(body) + 1) : 0;
  for (const [name, px] of [['--gap', above], ['--rest', below]]) if (body.style.getPropertyValue(name) !== px + 'px') body.style.setProperty(name, px + 'px');
 });
}
/* Has exactly these blocks in the page. Blocks that stay keep their elements. */
function draw(table, list, want) {
 const have = new Map([...table.tBodies].map(body => [+body.dataset.block, body])), fresh = [];
 let before = table.tHead;
 for (const b of want) {
  let body = have.get(b);
  if (!body) { before.insertAdjacentHTML('afterend', list.blockHtml(b)); body = before.nextElementSibling; fresh.push(body); }
  have.delete(b);
  before = body;
 }
 for (const body of have.values()) body.remove();
 list.setDrawn(want);
 layGaps(table, list);
 if (!fresh.length) return;
 paintRows(fresh);
 measure(table, list, fresh);
 markPlaying();
 scheduleDemand();
 for (const told of rowsDrawn) told(fresh);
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
export function syncRows() {
 for (const {table, list} of longTables()) {
  const z = zoom(), start = table.tHead.getBoundingClientRect().bottom, view = $('#main').getBoundingClientRect();
  const want = list.near((view.top - start) / z, (view.bottom - start) / z, AHEAD, KEEP, pinnedRows(table));
  if (want.join() !== list.drawn.join()) draw(table, list, want);
 }
}
/* The row of a long table that has the keyboard, before the page is drawn again. */
export function rowInFocus() {
 const row = document.activeElement?.closest?.('.tt[data-long] tbody tr');
 return row ? {ctx: row.closest('.tt').dataset.ctx, i: +row.dataset.i, song: row.dataset.song} : null;
}
/* A page was just drawn from HTML, which holds the blocks its lists had before. `focus` is the row that had the keyboard: its
   song can stand somewhere else now, and its row has to be there to take the keyboard again. */
export function settleRows(samePage, focus) {
 const tables = longTables();
 if (!tables.length) return;
 for (const {table, list} of tables) { layGaps(table, list); measure(table, list, table.tBodies); }
 // Another page still has to be scrolled to its own place.
 if (!samePage) { requestAnimationFrame(syncRows); return; }
 syncRows();
 const list = focus && tables.find(x => x.list.ctx === focus.ctx)?.list;
 if (!list) return;
 const row = list.rows[focus.i]?.dataset.song === focus.song ? list.rows[focus.i] : list.rows.find(r => r.dataset.song === focus.song);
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
 $('#main').addEventListener('scroll', syncRows, {passive: true});
 // Tab can reach a row that was kept out of sight: the rows after it are there before the next press.
 $('#view').addEventListener('focusin', e => { if (e.target.closest?.('.tt[data-long]')) syncRows(); });
 new ResizeObserver(syncRows).observe($('#main'));
}
