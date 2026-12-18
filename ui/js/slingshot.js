import {motionReduced} from './motion.js';
import {zoomFactor} from './shellZoom.js';
import {store} from './state.js';
import {$} from './ui/dom.js';

// Sidebar hover slingshot. One overlay (.sling) follows the pointer between the sidebar rows (Home, Library,
// Liked songs, playlists). Moving from one row to the next, the overlay's leading edge is thrown ahead
// with a little overshoot while its trailing edge stays behind (motion.css), so the highlight is pulled out toward
// where the pointer came from and then flung into the new row, up or down. Geometry goes through CSS custom
// properties (CSSOM), never through style attributes, and every move is computed from the rows' current boxes, so
// nothing accumulates: a rapid sweep simply retargets the last row.
export const ROW = '.navitem, .plrow';
export const GAP_IDS = ['nav', 'pllist'];   // the lists around the rows: moving across a gap keeps the highlight
export const PULL = 10;                      // px the highlight is pulled back toward where it came from
export const FAR = 1.5;                      // a throw of more than this many rows gets the softer lead curve (motion.css)
export const sign = n => n > 0 ? 1 : n < 0 ? -1 : 0;
/* +1 = travelling down the list, -1 = up. */
export const dirBetween = (fromTop, toTop) => sign(toTop - fromTop);
/* Entering from outside the list there is no previous row: use the way the pointer was moving, else the half of
   the row it came in through (top half = from above, so the highlight is thrown down). */
export function entryDir(y, top, height, lastY) {
 const dy = lastY == null ? 0 : y - lastY;
 return Math.abs(dy) >= 1 ? sign(dy) : y <= top + height / 2 ? 1 : -1;
}
/* The sidebar's border widths in CSS px. At fractional display scaling a 1px border is one physical pixel
   (0.8 CSS px at 125%), so these are read from the computed style, which keeps the fraction; clientLeft would round it. */
export function bordersOf(side) {
 const w = side.ownerDocument && side.ownerDocument.defaultView;
 if (!w) return {l: 0, r: 0, t: 0, b: 0};
 const c = w.getComputedStyle(side), px = v => parseFloat(v) || 0;
 return {l: px(c.borderLeftWidth), r: px(c.borderRightWidth), t: px(c.borderTopWidth), b: px(c.borderBottomWidth)};
}
/* A row's box as insets inside the sidebar's padding box: absolute insets resolve there, inside the border, so the
   overlay's edges match the row's edges exactly even with a fractional border (the sidebar has a 1px right border).
   getBoundingClientRect returns visual pixels under CSS zoom while computed borders and our CSS variables are logical;
   divide the rect differences by the zoom factor so 90-120% places the highlight on the row's real edges. */
export function boxOf(row, side) {
 const r = row.getBoundingClientRect(), s = side.getBoundingClientRect(), k = bordersOf(side);
 const z = zoomFactor(store.settings.zoom) || 1;
 // The overlay lives outside the scrolling list. Trim partially visible rows at its edges.
 const list = row.closest?.('#pllist')?.getBoundingClientRect();
 const top = list ? Math.max(list.top, r.top) : r.top;
 const bottom = list ? Math.min(list.bottom, r.bottom) : r.bottom;
 if (z === 1) return {l: r.left - s.left - k.l, r: s.right - k.r - r.right, t: top - s.top - k.t, b: s.bottom - k.b - r.bottom};
 return {l: (r.left - s.left) / z - k.l, r: (s.right - r.right) / z - k.r, t: (top - s.top) / z - k.t, b: (s.bottom - bottom) / z - k.b};
}
/* Overshoot is a share of the travel, so a long throw (a fast flick past rows) uses a softer curve than a neighbour move. */
export const isFar = (delta, rowHeight) => Math.abs(delta) > FAR * rowHeight;
/* The box stretched back toward where the pointer came from (dir +1 came from above, -1 from below). */
export const pulled = (box, dir, by = PULL) => dir > 0 ? {...box, t: box.t - by} : {...box, b: box.b - by};

/* The controller works on whatever it is given, so tests can drive it with plain objects. */
export function createSling(side, hl, doc = document, reduced = motionReduced) {
 const st = {row: null, x: null, y: null};
 const apply = b => { for (const [k, v] of [['--sl', b.l], ['--sr', b.r], ['--st', b.t], ['--sb', b.b]]) hl.style.setProperty(k, v + 'px'); };
 // The class is always rebuilt whole, so `far` and the direction never outlive the move they belong to.
 const show = (dir, far) => { hl.className = 'sling on' + (dir > 0 ? ' dn' : dir < 0 ? ' up' : '') + (dir && far ? ' far' : ''); };
 const settle = () => { st.row = null; hl.className = 'sling'; };
 // Place the highlight on a row with no travel: transitions off, geometry set, then back on. `shown` keeps it
 // visible (a re-sync) instead of fading it in.
 const place = (box, from, dir, shown) => {
  hl.className = shown ? 'sling on snap' : 'sling snap'; apply(from);
  void hl.offsetWidth;
  show(dir); apply(box);
 };
 function enter(row, y, lastY) {
  const box = boxOf(row, side), motion = !reduced();
  // The row the highlight was on was rebuilt under the pointer (a click re-renders the lists): carry on in place.
  if (st.row && !st.row.isConnected) { st.row = row; place(box, box, 0, true); return; }
  if (st.row && motion) {
   const delta = box.t - boxOf(st.row, side).t, dir = sign(delta) || 1;
   const z = zoomFactor(store.settings.zoom) || 1;
   show(dir, isFar(delta, row.getBoundingClientRect().height / z)); apply(box);
  } else {
   // First row: appear in place, pulled out toward the side the pointer came from, and fade in. With reduced motion
   // a row-to-row move swaps at once (no pull, no travel) and only entry and leave fade.
   const r = row.getBoundingClientRect(), dir = st.row ? dirBetween(boxOf(st.row, side).t, box.t) || 1 : entryDir(y, r.top, r.height, lastY);
   place(box, motion ? pulled(box, dir) : box, dir);
  }
  st.row = row;
 }
 const rowOf = t => t && t.closest ? t.closest(ROW) : null;
 const over = e => {
  if (e.pointerType === 'touch') return;
  const lastY = st.y; st.x = e.clientX; st.y = e.clientY;
  const row = rowOf(e.target);
  if (!row || !side.contains(row) || row === st.row) return;
  enter(row, e.clientY, lastY);
 };
 const move = e => { if (e.pointerType === 'touch') return; st.x = e.clientX; st.y = e.clientY; };
 const out = e => {
  if (e.pointerType === 'touch' || e.target.isConnected === false) return;   // a removed row says goodbye: ignore it
  const to = e.relatedTarget;
  if (!to || !side.contains(to)) { st.x = st.y = null; settle(); return; }          // left the sidebar (or the window)
  // The destination decides, wherever the exit began (a row, or a gap after the pointer already left the row):
  // another row or a gap keeps the highlight; the brand, a header, the rule or the sidebar's padding clear it.
  if (st.row && !rowOf(to) && !GAP_IDS.includes(to.id)) settle();
 };
 // After the lists re-render or the window changes size, the row under the pointer is a new element or has moved.
 function sync() {
  if (!st.row) return;
  if (st.row.isConnected) { const b = boxOf(st.row, side); place(b, b, 0, true); return; }
  const el = st.x == null ? null : doc.elementFromPoint(st.x, st.y), row = rowOf(el);
  if (row && side.contains(row)) { st.row = row; const b = boxOf(row, side); place(b, b, 0, true); } else settle();
 }
 // Scroll can move a different row under a stationary pointer without disconnecting the old one.
 function scroll() {
  if (st.x == null || st.y == null) return;
  const row = rowOf(doc.elementFromPoint(st.x, st.y));
  if (!row || !side.contains(row)) { settle(); return; }
  st.row = row;
  sync();
 }
 return {st, enter, over, move, out, sync, scroll, settle};
}

export let sling = null;
/* Called by the sidebar renderers: rows are rebuilt on route changes, sorting and filtering. */
export function syncSling() { if (sling) requestAnimationFrame(() => sling && sling.sync()); }
export function initSlingshot() {
 const side = $('.side');
 if (!side || sling) return;
 const hl = document.createElement('span');
 hl.className = 'sling'; hl.setAttribute('aria-hidden', 'true');
 side.append(hl);
 sling = createSling(side, hl);
 side.addEventListener('pointerover', sling.over);
 side.addEventListener('pointermove', sling.move, {passive: true});
 side.addEventListener('pointerout', sling.out);
 side.addEventListener('click', syncSling);
 $('#pllist').addEventListener('scroll', sling.scroll, {passive: true});
 window.addEventListener('resize', syncSling);
 side.classList.add('sling-on');   // from here the overlay draws the row hover; without it the plain row hover stays
}
