import {motionReduced} from '../motion.js';
import {zoomFactor} from '../shellZoom.js';
import {store} from '../state.js';

/* ---------- Sidebar playlist motion (handoffs-2026-12-18/sidebar) ----------
   The handoff's numbers, shapes and rules, ported onto the real playlist sidebar (views/sidebar.js owns the rows, groups,
   filters and providers; sidebar-motion.css owns the CSS). This module holds the parts that need the DOM to stay put:
   - morphList: redraws the list by keyed patching instead of replacing its HTML, so a row that stops matching the search
     keeps its element and can fold away, and rows keep their elements when the order changes, which is what lets them glide;
   - flipRows: the FLIP glide to a new order (240 ms, 12 ms stagger for up to 8 moved rows);
   - bindListDrag: pointer drag to reorder (4px threshold, lift, make way, edge scroll, settle with overshoot, no click after
     a real drag, no drag while the search has text);
   Reduced motion (the setting or the OS) skips the FLIP and the settle timer; every behaviour still works. */
export const MOTION = {
 searchOpen: 220, searchClose: 160, searchTextDelay: 60, searchText: 120, rowFold: 160, rowFade: 120, menuOpen: 140, menuClose: 100,
 sortMove: 240, sortStagger: 12, sortStaggerMax: 8, dragThreshold: 4, dragLift: 120, dragShift: 160, drop: 200,
 dropEase: 'cubic-bezier(.3,1.3,.5,1)', dragScale: 1.03, ease: 'cubic-bezier(.2,.8,.2,1)', easeIn: 'cubic-bezier(.4,0,1,1)', edge: 40, edgeStep: 8
};
const zoom = () => zoomFactor(store.settings.zoom) || 1;

/* ---------- Keyed patching ---------- */
let canPatch = null;
function patchable(el) {
 if (!el || typeof el.insertBefore !== 'function' || !el.children) return false;
 if (canPatch === null) {
  try { const t = document.createElement('template'); canPatch = !!(t && t.content && t.content.children !== undefined && typeof t.content.children.length === 'number'); } catch { canPatch = false; }
 }
 return canPatch;
}
const keyOf = n => n.getAttribute('data-mk');
const KEEP_CLASSES = ['lifted', 'dropping'];
/* Same attributes as the new node, except style (a drag sets transforms there) and the classes a drag adds. */
function syncAttrs(c, n) {
 for (const a of [...c.attributes]) if (a.name !== 'style' && !n.hasAttribute(a.name)) c.removeAttribute(a.name);
 for (const a of [...n.attributes]) {
  if (a.name === 'style') continue;
  let v = a.value;
  if (a.name === 'class') v = [v, ...KEEP_CLASSES.filter(k => c.classList.contains(k))].filter(Boolean).join(' ');
  if (c.getAttribute(a.name) !== v) c.setAttribute(a.name, v);
 }
}
const hasKeyed = n => [...n.children].some(k => keyOf(k));
function patchNode(c, n) {
 syncAttrs(c, n);
 if (hasKeyed(n)) { syncChildren(c, n); return; }
 const html = n.innerHTML;
 if ((c._mh !== undefined ? c._mh : c.innerHTML) !== html) c.innerHTML = html;
 c._mh = html;
}
/* Children carry data-mk keys (a row's playlist id, a group's id, the wrappers inside them); a keyed child that is still
   wanted keeps its element, a plain child is reused when its markup is identical, anything else is adopted or removed. */
function syncChildren(cur, next) {
 const keyed = new Map(), plain = [];
 for (const c of cur.children) { const k = keyOf(c); if (k) keyed.set(k, c); else plain.push(c); }
 const want = [];
 for (const n of [...next.children]) {
  const k = keyOf(n);
  if (k) {
   const c = keyed.get(k);
   if (c) { keyed.delete(k); patchNode(c, n); want.push(c); } else want.push(n);
  } else {
   const i = plain.findIndex(c => c.outerHTML === n.outerHTML);
   want.push(i >= 0 ? plain.splice(i, 1)[0] : n);
  }
 }
 let i = 0;
 for (const n of want) { const at = cur.children[i]; if (at !== n) cur.insertBefore(n, at || null); i++; }
 while (cur.children.length > want.length) cur.lastElementChild.remove();
}
/* Redraws `el` from `html` by patching. Returns false where the page has no real DOM to patch (the string-only test
   stand-in), and the caller sets innerHTML as before. */
export function morphList(el, html) {
 if (!patchable(el)) return false;
 const t = document.createElement('template');
 t.innerHTML = html;
 syncChildren(el, t.content);
 return true;
}

/* ---------- FLIP: rows glide to their new order ---------- */
export function rowTops(list) {
 const tops = new Map();
 if (!list || typeof list.querySelectorAll !== 'function') return tops;
 for (const r of list.querySelectorAll('.plr[data-id]')) tops.set(r.dataset.id, r.getBoundingClientRect().top);
 return tops;
}
/* Animate every visible row that moved from translateY(old - new) to none: 240 ms, the standard easing, fill backwards, the
   delay 12 ms x the row's place among the moved rows, capped at 8. Rows folded away do not animate. While it runs the list
   has .sorting, which turns the row fold transitions off. */
export function flipRows(list, before) {
 if (!list || !before || motionReduced() || typeof list.querySelectorAll !== 'function') return 0;
 const z = zoom();
 let moved = 0;
 list.classList.add('sorting');
 for (const r of list.querySelectorAll('.plr[data-id]')) {
  const was = before.get(r.dataset.id);
  if (was === undefined || r.classList.contains('gone') || typeof r.animate !== 'function') continue;
  const dy = (was - r.getBoundingClientRect().top) / z;
  if (!dy) continue;
  const delay = Math.min(moved, MOTION.sortStaggerMax) * MOTION.sortStagger;
  moved++;
  r.animate([{transform: 'translateY(' + dy + 'px)'}, {transform: 'none'}], {duration: MOTION.sortMove, delay, easing: MOTION.ease, fill: 'backwards'});
 }
 clearTimeout(list._sortTimer);
 list._sortTimer = setTimeout(() => list.classList.remove('sorting'), MOTION.sortMove + MOTION.sortStagger * MOTION.sortStaggerMax + 30);
 return moved;
}

/* ---------- Drag to reorder ---------- */
let drag = null;
export const isDragging = () => drag !== null;
/* The drag arithmetic, pure so it can be checked: where the dragged row is (clamped so it cannot pass either end of its list),
   which spot that means (the nearest whole row) and how far each other row moves to make way (one row pitch). */
export const dragOffset = (travel, from, count, pitch) => Math.max(-from * pitch, Math.min((count - 1 - from) * pitch, travel));
export const dragTarget = (off, from, count, pitch) => Math.max(0, Math.min(count - 1, from + Math.round(off / pitch)));
export const makeWay = (i, from, to, pitch) => i === from ? 0 : from < to && i > from && i <= to ? -pitch : from > to && i < from && i >= to ? pitch : 0;
const visibleRows = box => [...box.children].filter(c => c.classList.contains('plr') && !c.classList.contains('gone') && c.dataset.id);
/* hooks: {canDrag(): whether a drag may start now (false while the search has text),
           onDrop(ids, box): saves the new order of the rows in `box` and redraws the list}.
   onCancel(): called after a cancelled drag (Escape, the pointer lost) so a redraw held back meanwhile can run.
   Returns {cancel}. The scroll container is `list`; rows live in `list` or inside a group's row box. */
export function bindListDrag(list, hooks) {
 let noClick = false;
 list.addEventListener('click', e => { if (noClick) { e.preventDefault(); e.stopPropagation(); } }, true);
 // The cover image inside a row would otherwise start the browser's own image drag and cancel the pointer.
 list.addEventListener('dragstart', e => { if (e.target && e.target.closest && e.target.closest('.plr')) e.preventDefault(); });
 list.addEventListener('pointerdown', e => {
  if (e.button !== 0 || e.pointerType === 'touch' || drag || !hooks.canDrag()) return;
  const button = e.target && e.target.closest ? e.target.closest('.plrow') : null;
  const row = button ? button.closest('.plr') : null;
  if (!row || row.classList.contains('gone') || !row.dataset.id) return;
  const y0 = e.clientY;
  let started = false;
  const move = ev => {
   const dy = ev.clientY - y0;
   if (!started) { if (Math.abs(dy) < MOTION.dragThreshold) return; started = true; begin(list, row, hooks); }
   follow(dy, ev.clientY);
  };
  const stop = () => { window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', up); window.removeEventListener('pointercancel', abort); window.removeEventListener('keydown', key, true); };
  const up = () => { stop(); if (started) { noClick = true; setTimeout(() => { noClick = false; }, 0); end(hooks); } };
  const abort = () => { stop(); if (started) { noClick = true; setTimeout(() => { noClick = false; }, 0); cancel(); } };
  const key = ev => { if (ev.key === 'Escape' && started) { ev.preventDefault(); ev.stopPropagation(); abort(); } };
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', abort);
  window.addEventListener('keydown', key, true);
 });
 return {cancel};
}
function begin(list, row, hooks) {
 const box = row.parentElement, els = visibleRows(box), z = zoom();
 const from = els.indexOf(row);
 // One row's pitch (the row and its 2px gap), measured from the first two rows; 54px when there is only one.
 const h = els.length > 1 ? (els[1].getBoundingClientRect().top - els[0].getBoundingClientRect().top) / z : 54;
 drag = {list, box, els, from, to: from, h, scroll0: list.scrollTop, z, onCancel: hooks.onCancel};
 list.classList.add('drag-on');
 els[from].classList.add('lifted');
}
function follow(dy, y) {
 if (!drag) return;
 const d = drag;
 // Within 40px of the list's top or bottom edge it scrolls 8px each time the pointer moves.
 const r = d.list.getBoundingClientRect();
 if (y < r.top + MOTION.edge) d.list.scrollTop -= MOTION.edgeStep; else if (y > r.bottom - MOTION.edge) d.list.scrollTop += MOTION.edgeStep;
 // The dragged row follows the pointer with no transition and cannot go past the ends of its list.
 const off = dragOffset(dy / d.z + d.list.scrollTop - d.scroll0, d.from, d.els.length, d.h);
 d.els[d.from].style.transform = 'translateY(' + off + 'px)';
 // The target spot is the nearest whole row; the rows between where the row started and where it is move by one row.
 d.to = dragTarget(off, d.from, d.els.length, d.h);
 d.els.forEach((o, i) => {
  if (i === d.from) return;
  const shift = makeWay(i, d.from, d.to, d.h);
  o.style.transform = shift ? 'translateY(' + shift + 'px)' : '';
 });
}
const clearDrag = d => {
 for (const x of d.list.querySelectorAll('.plr')) { x.style.transform = ''; x.classList.remove('lifted', 'dropping'); }
 d.list.classList.remove('drag-on');
};
function end(hooks) {
 if (!drag) return;
 const d = drag, row = d.els[d.from];
 const ids = d.els.map(x => x.dataset.id);
 const [moved] = ids.splice(d.from, 1);
 ids.splice(d.to, 0, moved);
 const commit = () => {
  // Save the order and clear the transforms in the same task, so the rows do not jump back for a frame.
  drag = null;
  hooks.onDrop(ids, d.box);
  clearDrag(d);
 };
 // Settle into the spot with a small overshoot; the lift scale and shadow go away at the same time.
 row.classList.remove('lifted'); row.classList.add('dropping');
 row.style.transform = 'translateY(' + (d.to - d.from) * d.h + 'px)';
 if (motionReduced()) commit(); else setTimeout(commit, MOTION.drop);
}
export function cancel() {
 if (!drag) return;
 const d = drag; drag = null;
 clearDrag(d);
 // Redraws that arrived during the drag were held back (isDragging): draw them now, the list may have changed.
 if (d.onCancel) d.onCancel();
}
