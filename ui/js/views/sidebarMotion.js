import {motionReduced} from '../motion.js';
import {zoomFactor} from '../shellZoom.js';
import {isMacPlatform} from '../shortcuts.js';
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
let drag = null, justEnded = false;
export const isDragging = () => drag !== null;
/* True for the moment after a real drag ended: the click that follows it can land anywhere (over the count bar, outside the
   list), so a click-away handler must not read it as a click. */
export const dragJustEnded = () => justEnded;
const markEnded = () => { justEnded = true; setTimeout(() => { justEnded = false; }, 0); };
/* The drag arithmetic, pure so it can be checked: where the dragged row is (clamped so it cannot pass either end of its list),
   which spot that means (the nearest one) and how far each other row moves to make way (the dragged row's own pitch). */
export const makeWay = (i, from, to, pitch) => i === from ? 0 : from < to && i > from && i <= to ? -pitch : from > to && i < from && i >= to ? pitch : 0;
/* The same arithmetic for rows of different heights (an Up next row that can't play has a second line). `tops` are the rows'
   tops measured from the first row, `heights` their own heights. A row's pitch is the distance to the next row; the last row's is its
   height plus the gap the first two rows show. The dragged row's spots are where its top would sit in each place of the list:
   the rows around it keep their order, so spot k is the pitches of the first k other rows added up. Rows it passes make way
   by its own pitch. */
export function dragGeometry(tops, heights, from) {
 const n = tops.length, gap = n > 1 ? Math.max(0, tops[1] - tops[0] - heights[0]) : 0;
 const pitches = tops.map((t, i) => i + 1 < n ? tops[i + 1] - t : heights[i] + gap);
 const slot = [0];
 for (let i = 0; i < n; i++) if (i !== from) slot.push(slot[slot.length - 1] + pitches[i]);
 slot.length = n;
 return {pitch: pitches[from], slot, top: tops[from]};
}
export const slotOffset = (travel, g) => Math.max(-g.top, Math.min(g.slot[g.slot.length - 1] - g.top, travel));
export const slotTarget = (off, g) => {
 let best = 0, dist = Infinity;
 g.slot.forEach((s, k) => { const d = Math.abs(g.top + off - s); if (d < dist) { dist = d; best = k; } });
 return best;
};
/* Within 40px of a scroller's top or bottom edge it scrolls 8px each time the pointer moves. `inset` pulls an edge in
   where something covers it (the sticky top bar over the page). Shared by the list drag and the drag-to-drop layer. */
export function edgeScroll(el, y, inset = {}) {
 if (!el || typeof el.getBoundingClientRect !== 'function') return 0;
 const r = el.getBoundingClientRect(), top = r.top + (inset.top || 0), bottom = r.bottom - (inset.bottom || 0);
 if (y < top + MOTION.edge) { el.scrollTop -= MOTION.edgeStep; return -1; }
 if (y > bottom - MOTION.edge) { el.scrollTop += MOTION.edgeStep; return 1; }
 return 0;
}
/* The sidebar's rows, the default for every hook below. Other lists (Up next, a playlist's tracks) pass their own. */
const SIDEBAR_DRAG = {
 row: '.plr', handle: '.plrow', ignore: '', cls: 'drag-on', pitch: 54,
 idOf: r => r.dataset.id,
 skip: r => r.classList.contains('gone') || !r.dataset.id,
 scroller: list => list,
 inset: () => ({})
};
const rowsOf = (box, h) => [...box.children].filter(c => c.matches(h.row) && !h.skip(c));
/* hooks: {canDrag(): whether a drag may start now (false while the search has text),
           onDrop(ids, box, info): saves the new order of the rows in `box` and redraws the list; info is {from, to, id},
           press(event): false to refuse a drag for this press (a held modifier key, say),
           begin(row, rows): called once when the drag starts (the caller can mark the other selected rows),
           onCancel(): called after a cancelled drag (Escape, the pointer lost) so a redraw held back meanwhile can run,
          part(row): for a list that has only some of its rows in the page, {ids, tops, heights} of all rows and els(), an
           array with the rows that are drawn now at their own places; null for a list that is all there,
           and optionally row, handle, ignore, cls, pitch, idOf, skip, scroller, inset to bind another list of rows}.
   Rows live in `list` or inside a group's row box; the scroll container is hooks.scroller(list) (the list itself by default).
   Returns {cancel}. */
export function bindListDrag(list, userHooks) {
 const hooks = {...SIDEBAR_DRAG, ...userHooks};
 let noClick = false;
 // Immediate: another click handler on the same element (the selection's) must not see the click that ends a drag.
 list.addEventListener('click', e => { if (noClick) { e.preventDefault(); e.stopPropagation(); if (e.stopImmediatePropagation) e.stopImmediatePropagation(); } }, true);
 // The cover image inside a row would otherwise start the browser's own image drag and cancel the pointer.
 list.addEventListener('dragstart', e => { if (e.target && e.target.closest && e.target.closest(hooks.row)) e.preventDefault(); });
 list.addEventListener('pointerdown', e => {
  // Control+click is the right button on a Mac: it opens a menu, and a finger that slides a little must not move the row.
  if (e.ctrlKey && isMacPlatform()) return;
  if (e.button !== 0 || e.pointerType === 'touch' || drag || !hooks.canDrag() || (hooks.press && !hooks.press(e))) return;
  if (!e.target || !e.target.closest || (hooks.ignore && e.target.closest(hooks.ignore))) return;
  const row = e.target.closest(hooks.row);
  if (!row || !list.contains(row) || hooks.skip(row) || !(row.matches(hooks.handle) || e.target.closest(hooks.handle))) return;
  const y0 = e.clientY;
  let started = false;
  const move = ev => {
   const dy = ev.clientY - y0;
   // Leaving the list sideways turns the same gesture into a copy to another list.
   if (hooks.transfer && Math.abs(ev.clientX - e.clientX) >= MOTION.dragThreshold && list.contains(row)) {
    const bounds = hooks.scroller(list).getBoundingClientRect();
    if (ev.clientX < bounds.left || ev.clientX > bounds.right) {
     stop();
     if (started) cancel();
     hooks.transfer(row, ev);
     return;
    }
   }
   if (!started) {
    if (Math.abs(dy) < MOTION.dragThreshold) return;
    if (drag || !hooks.canDrag() || !list.contains(row)) { stop(); return; }
    started = true;
    begin(list, row, hooks);
   }
   follow(dy, ev.clientY);
  };
  const stop = () => { window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', up); window.removeEventListener('pointercancel', abort); window.removeEventListener('keydown', key, true); };
  const up = () => { stop(); if (started) { noClick = true; markEnded(); setTimeout(() => { noClick = false; }, 0); end(hooks); } };
  const abort = () => { stop(); if (started) { noClick = true; markEnded(); setTimeout(() => { noClick = false; }, 0); cancel(); } };
  const key = ev => { if (ev.key === 'Escape' && started) { ev.preventDefault(); ev.stopPropagation(); abort(); } };
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', abort);
  window.addEventListener('keydown', key, true);
 });
 return {cancel};
}
function begin(list, row, hooks) {
 const box = row.parentElement, z = zoom(), part = hooks.part ? hooks.part(row) : null;
 const els = part ? part.els() : rowsOf(box, hooks), from = els.indexOf(row);
 // Each row's real position, so a taller row (an unavailable one) never skews the spots; the hook's default pitch when there is
 // only one row.
 const rects = part ? [] : els.map(e => e.getBoundingClientRect()), top0 = part ? 0 : rects[0].top;
 const geo = part ? dragGeometry(part.tops, part.heights, from) : dragGeometry(rects.map(r => (r.top - top0) / z), rects.map(r => r.height / z), from);
 if (els.length < 2) geo.slot = [0], geo.pitch = hooks.pitch;
 const scroller = hooks.scroller(list);
 drag = {list, box, els, part, from, to: from, geo, scroller, hooks, scroll0: scroller.scrollTop, z};
 scroller.classList.add(hooks.cls);
 els[from].classList.add('lifted');
 // A drag that began on text must not leave it selected behind the row.
 if (typeof getSelection === 'function') { const sel = getSelection(); if (sel && sel.removeAllRanges) sel.removeAllRanges(); }
 if (hooks.begin) hooks.begin(row, els);
}
function follow(dy, y) {
 if (!drag) return;
 const d = drag;
 edgeScroll(d.scroller, y, d.hooks.inset(d.scroller));
 // The dragged row follows the pointer with no transition and cannot go past the ends of its list.
 const off = slotOffset(dy / d.z + d.scroller.scrollTop - d.scroll0, d.geo);
 d.els[d.from].style.transform = 'translateY(' + off + 'px)';
 // The target spot is the nearest one; the rows between where the row started and where it is move by the row's own height.
 d.to = slotTarget(off, d.geo);
 spread(d);
}
function spread(d) {
 if (d.part) d.els = d.part.els();
 d.els.forEach((o, i) => {
  if (i === d.from) return;
  const shift = makeWay(i, d.from, d.to, d.geo.pitch);
  o.style.transform = shift ? 'translateY(' + shift + 'px)' : '';
 });
}
/* Rows came into the page during a drag: they stand where the drag has moved the others. */
export function spreadDrag() { if (drag && drag.part) spread(drag); }
const clearDrag = d => {
 d.els.forEach(x => { x.style.transform = ''; x.classList.remove('lifted', 'dropping'); });
 d.scroller.classList.remove(d.hooks.cls);
 if (d.hooks.finish) d.hooks.finish();
};
function end(hooks) {
 if (!drag) return;
 const d = drag, row = d.els[d.from];
 const ids = d.part ? d.part.ids.slice() : d.els.map(x => hooks.idOf(x));
 const [moved] = ids.splice(d.from, 1);
 ids.splice(d.to, 0, moved);
 const commit = () => {
  // Save the order and clear the transforms in the same task, so the rows do not jump back for a frame.
  drag = null;
  hooks.onDrop(ids, d.box, {from: d.from, to: d.to, id: moved});
  clearDrag(d);
 };
 // Settle into the spot with a small overshoot; the lift scale and shadow go away at the same time.
 row.classList.remove('lifted'); row.classList.add('dropping');
 row.style.transform = 'translateY(' + (d.geo.slot[d.to] - d.geo.top) + 'px)';
 if (motionReduced()) commit(); else setTimeout(commit, MOTION.drop);
}
export function cancel() {
 if (!drag) return;
 const d = drag; drag = null;
 clearDrag(d);
 // Redraws that arrived during the drag were held back (isDragging): draw them now, the list may have changed.
 if (d.hooks.onCancel) d.hooks.onCancel();
}
/* A redraw of `el` (the page, the Now playing panel) would leave a drag holding rows that are gone: drop it first. */
export function cancelWithin(el) {
 if (drag && el && typeof el.contains === 'function' && el.contains(drag.box)) cancel();
}
