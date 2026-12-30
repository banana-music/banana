import {keyOk} from './logic/availability.js';
import {listOf, rowElement, rowEntry} from './logic/rowWindow.js';
import {clickSelect, extendSelect, selectAll} from './logic/selection.js';
import {selectKey} from './shortcuts.js';
import {S} from './state.js';
import {$, $$} from './ui/dom.js';
import {dragJustEnded} from './views/sidebarMotion.js';

/* Page rows use library ids. A playlist slot or queue key identifies a particular
   occurrence, even when two rows play exactly the same recording. */
export const ROW = '.tt tbody tr[data-song], .findRows .findRow[data-song]';
// What a click inside a row keeps for itself: play, like, links and the title buttons. Plain clicks on those do their own
// job; with Ctrl, Cmd or Shift held they select instead.
const OWN = 'button, a, input, select, textarea, [role=slider], [contenteditable]';

export const QUEUE_ROW = '#np .uprow, #fsQueue .uprow';
export const sel = {ids: new Set(), anchor: -1, queue: false};
let routeKey = '', anchorKey;
const listeners = new Set();
export const watchSelection = fn => { listeners.add(fn); return () => listeners.delete(fn); };
export const drawnRows = () => $$(ROW, $('#view'));
/* Every song row of the page from top to bottom. The rows of a long table are its entries, also those that are not drawn. */
export function rows() {
 const out = [];
 let last = null;
 for (const el of drawnRows()) {
  const list = listOf(el.closest?.('.tt'));
  if (!list) out.push(el);
  else if (list !== last) for (const row of list.rows) out.push(row);
  last = list;
 }
 return out;
}
const queueButton = row => row.querySelector?.('.upbtn[data-key]');
const queueKey = row => Number(queueButton(row)?.dataset.key);
const slotKey = (song, slot) => JSON.stringify([song, String(slot)]);
function pageKey(row) {
 const {song, playlistIndex, i, ai} = row.dataset;
 if (playlistIndex !== undefined) return slotKey(song, playlistIndex);
 if (ai !== undefined) return slotKey(song, row.dataset.fk || ai);
 if ((row.list?.ctx ?? row.closest?.('.tt')?.dataset?.ctx)?.startsWith('playlist:')) return slotKey(song, i);
 return song;
}
export const isSelected = row => !sel.queue && sel.ids.has(pageKey(row));
/* Whether `el` lies in one of several selected rows, on the page or in Up next. */
export function inSelection(el) {
 const row = count() > 1 && typeof el?.closest === 'function' ? el.closest(ROW + ', ' + QUEUE_ROW) : null;
 if (!row) return false;
 return queueButton(row) ? sel.queue && sel.ids.has(queueKey(row)) : isSelected(row);
}
export const selectedRows = () => rows().filter(isSelected);
const entries = () => S.up.filter(e => keyOk(e.key));
export const selectedEntries = () => sel.queue ? entries().filter(e => sel.ids.has(e.key)) : [];
export const selectedIds = () => sel.queue ? selectedEntries().map(e => e.song) : selectedRows().map(r => r.dataset.song);
export const count = () => sel.ids.size;
const keys = queue => queue ? entries().map(e => e.key) : rows().map(pageKey);
export function paintQueue() {
 for (const row of $$(QUEUE_ROW)) {
  const button = queueButton(row);
  const on = sel.queue && sel.ids.has(Number(button?.dataset.key));
  row.classList.toggle('selected', on);
  if (button) button.setAttribute('aria-description', (on ? 'Selected. ' : '') + selectKey() + ' toggles selection.');
 }
}
/* Marks the selected rows among these. */
function mark(rows) {
 for (const r of rows) {
  const on = isSelected(r);
  r.classList.toggle('selected', on);
  const play = r.querySelector?.('.findNum');
  if (play) play.setAttribute('aria-description', (on ? 'Selected. ' : '') + selectKey() + ' toggles selection.');
  else if (on) r.setAttribute('aria-selected', 'true');
  else r.removeAttribute('aria-selected');
 }
}
/* New rows of a long table (listRows.js): the selection itself has not changed. */
export function paintRows(bodies) { if (!sel.queue && count()) for (const body of bodies) mark(body.rows); }
function paint() {
 mark(drawnRows());
 $('#view')?.classList?.toggle('has-sel', !sel.queue && count() > 0);
 paintQueue();
 for (const f of listeners) f(sel);
}
function setSel(next, queue, ids) {
 Object.assign(sel, next, {queue});
 anchorKey = ids[sel.anchor];
 paint();
}
export function clearSel() {
 if (!count() && sel.anchor < 0 && !sel.queue) return false;
 setSel({ids: new Set(), anchor: -1}, false, []);
 return true;
}
function reconcile() {
 const ids = keys(sel.queue), present = new Set(ids);
 sel.ids = new Set([...sel.ids].filter(id => present.has(id)));
 sel.anchor = ids.indexOf(anchorKey);
 if (!count()) { sel.anchor = -1; sel.queue = false; }
 paint();
}
export function afterRender(route) {
 const key = JSON.stringify(route || {});
 if (key !== routeKey) {
  routeKey = key;
  if (!sel.queue) { sel.ids.clear(); anchorKey = undefined; }
 }
 reconcile();
}
export function afterQueueRender() {
 if (sel.queue) reconcile();
 else paintQueue();
}
// Map the original slots to their destinations before the sorted rows redraw.
export function moveSelection(old, base, order) {
 if (sel.queue || !count()) return;
 const moved = new Map(order.map((slot, i) => [slotKey(old[slot], slot), slotKey(old[slot], base[i])]));
 sel.ids = new Set([...sel.ids].map(key => moved.get(key) ?? key));
 anchorKey = moved.get(anchorKey) ?? anchorKey;
}
function context(row) {
 const key = queueKey(row), queue = keyOk(key);
 const ids = keys(queue);
 const at = queue ? ids.indexOf(key) : rows().indexOf(rowEntry(row));
 const current = queue === sel.queue ? sel : {ids: new Set(), anchor: -1};
 return {ids, at, current, queue};
}
export function selectRow(row, mods = {}) {
 const {ids, at, current, queue} = context(row);
 if (at < 0) return false;
 setSel(clickSelect(current, ids, at, mods), queue, ids);
 return true;
}
export function extendFrom(row, delta) {
 const {ids, at, current, queue} = context(row);
 if (at < 0) return false;
 const r = extendSelect(current, ids, at, delta);
 if (!r) return false;
 const target = queue ? row.parentElement.querySelector('.upbtn[data-key="' + ids[r.to] + '"]') : rowElement(rows()[r.to]);
 if (!target) return false;
 setSel(r.sel, queue, ids);
 (target.querySelector?.('.findNum') || target).focus();
 return true;
}
export function selectEvery(queue = false) {
 const ids = keys(queue);
 if (!ids.length) return false;
 setSel(selectAll(ids), queue, ids);
 return true;
}

/* ---------- Mouse ---------- */
export function initSelection() {
 const selectable = ROW + ', ' + QUEUE_ROW;
 for (const root of ['#view', '#np', '#fs']) bindRows($(root), selectable);
 // A click away from the rows, the count bar and the menus clears the selection.
 document.addEventListener('click', e => {
  if (!sel.ids.size || !e.target.closest || dragJustEnded()) return;
  if (e.target.closest(selectable + ', #selbar, #menu, #toast, dialog') || !document.body.contains(e.target)) return;
  clearSel();
 });
}
function bindRows(view, selectable) {
 // A press with Ctrl, Cmd or Shift must not start the browser's own text selection or a link drag.
 view.addEventListener('mousedown', e => { if ((e.ctrlKey || e.metaKey || e.shiftKey) && e.target.closest && e.target.closest(selectable)) e.preventDefault(); });
 view.addEventListener('click', e => {
  const row = e.target.closest ? e.target.closest(selectable) : null;
  if (!row || e.button) return;
  const mods = {ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey};
  if (row.closest('.uprow') && !mods.ctrl && !mods.shift) return;
  const own = e.target.closest(OWN);
  if (own && !mods.ctrl && !mods.shift) return;
  if (own) { e.preventDefault(); e.stopPropagation(); }
  // A plain click on a row that is the whole selection leaves it as it is; on any other row it becomes the selection.
  if (!mods.ctrl && !mods.shift && sel.ids.size === 1 && isSelected(row)) return;
  if (selectRow(row, mods)) (queueButton(row) || row.querySelector('.findNum') || row).focus({preventScroll: true});
 }, true);
}
