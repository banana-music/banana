import {clickSelect, extendSelect, selectAll} from './logic/selection.js';
import {$, $$} from './ui/dom.js';
import {dragJustEnded} from './views/sidebarMotion.js';

/* ---------- Multi-select: the rows that are selected (backlog item 37) ----------
   Songs are selected by id, so a selection survives every redraw of the page (a like, a late cover, a sort): afterRender()
   marks the rows again. It is cleared when the page changes, on Escape and on a click away. The rules are pure and live in
   logic/selection.js; batch.js draws the count bar and runs the actions. Selectable rows are the song rows of the track
   tables and of the search results, in the order they are on screen.
   Mouse: click selects that row, Ctrl or Cmd click toggles it, Shift click selects the range from the last one clicked.
   Keyboard (batch.js): Space toggles the focused row, Shift+Up and Shift+Down extend, Ctrl or Cmd+A selects every row. */
export const ROW = '.tt tbody tr[data-song], .findRows .findRow[data-song]';
// What a click inside a row keeps for itself: play, like, links and the title buttons. Plain clicks on those do their own
// job; with Ctrl, Cmd or Shift held they select instead.
const OWN = 'button, a, input, select, textarea, [role=slider], [contenteditable]';

export const sel = {ids: new Set(), anchor: -1};
let routeKey = '';
const listeners = new Set();
export const watchSelection = fn => { listeners.add(fn); return () => listeners.delete(fn); };
export const rows = () => $$(ROW, $('#view'));
export const rowIds = () => rows().map(r => r.dataset.song);
/* The selected ids once each, top to bottom as they are on screen. */
export function selectedIds() {
 const seen = new Set(), out = [];
 for (const id of rowIds()) if (sel.ids.has(id) && !seen.has(id)) { seen.add(id); out.push(id); }
 return out;
}
export const count = () => sel.ids.size;
function paint() {
 const view = $('#view');
 for (const r of rows()) {
  const on = sel.ids.has(r.dataset.song);
  r.classList.toggle('selected', on);
  if (on) r.setAttribute('aria-selected', 'true'); else r.removeAttribute('aria-selected');
 }
 if (view && view.classList) view.classList.toggle('has-sel', sel.ids.size > 0);
 for (const f of listeners) f(sel);
}
export function setSel(next) {
 sel.ids = next.ids; sel.anchor = next.anchor;
 paint();
}
export function clearSel() {
 if (!sel.ids.size && sel.anchor < 0) return false;
 sel.ids = new Set(); sel.anchor = -1;
 paint();
 return true;
}
/* Called after the page is drawn: a new page starts with nothing selected; the same page keeps the songs that are still on it. */
export function afterRender(route) {
 const key = JSON.stringify(route || {});
 if (key !== routeKey) { routeKey = key; sel.ids = new Set(); sel.anchor = -1; }
 else if (sel.ids.size) {
  const on = new Set(rowIds());
  const kept = new Set([...sel.ids].filter(id => on.has(id)));
  if (kept.size !== sel.ids.size) sel.ids = kept;
  if (!kept.size) sel.anchor = -1;
 }
 paint();
}
export function selectRow(row, mods = {}) {
 const ids = rowIds(), at = rows().indexOf(row);
 if (at < 0) return false;
 setSel(clickSelect(sel, ids, at, mods));
 return true;
}
/* Shift+Arrow on the focused row: extend the range to the neighbour and move focus there. */
export function extendFrom(row, delta) {
 const all = rows(), at = all.indexOf(row);
 if (at < 0) return false;
 const r = extendSelect(sel, all.map(x => x.dataset.song), at, delta);
 if (!r) return false;
 if (sel.anchor < 0 || !sel.ids.size) r.sel.anchor = at;
 setSel(r.sel);
 if (typeof all[r.to].focus === 'function') all[r.to].focus();
 return true;
}
export function selectEvery() {
 const ids = rowIds();
 if (!ids.length) return false;
 setSel(selectAll(ids));
 return true;
}
export const isSelected = id => sel.ids.has(id);

/* ---------- Mouse ---------- */
export function initSelection() {
 const view = $('#view');
 // A press with Ctrl, Cmd or Shift must not start the browser's own text selection or a link drag.
 view.addEventListener('mousedown', e => { if ((e.ctrlKey || e.metaKey || e.shiftKey) && e.target.closest && e.target.closest(ROW)) e.preventDefault(); });
 view.addEventListener('click', e => {
  const row = e.target.closest ? e.target.closest(ROW) : null;
  if (!row || e.button) return;
  const mods = {ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey};
  const own = e.target.closest(OWN);
  if (own && !mods.ctrl && !mods.shift) return;
  if (own) { e.preventDefault(); e.stopPropagation(); }
  // A plain click on a row that is the whole selection leaves it as it is; on any other row it becomes the selection.
  if (!mods.ctrl && !mods.shift && sel.ids.size === 1 && sel.ids.has(row.dataset.song)) return;
  selectRow(row, mods);
 }, true);
 // A click away from the rows, the count bar and the menus clears the selection.
 document.addEventListener('click', e => {
  if (!sel.ids.size || !e.target.closest || dragJustEnded()) return;
  if (e.target.closest(ROW + ', #selbar, #menu, #toast, dialog') || !document.body.contains(e.target)) return;
  clearSel();
 });
}
