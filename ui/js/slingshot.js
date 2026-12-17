import {motionReduced} from './motion.js';
import {$} from './ui/dom.js';

// Sidebar hover slingshot. One overlay (.sling) follows the pointer between the sidebar rows (Home, Library,
// Liked songs, playlists, Settings). Moving from one row to the next, the overlay's leading edge is thrown ahead
// with a little overshoot while its trailing edge stays behind (motion.css), so the highlight is pulled out toward
// where the pointer came from and then flung into the new row, up or down. Geometry goes through CSS custom
// properties (CSSOM), never through style attributes, and every move is computed from the rows' current boxes, so
// nothing accumulates: a rapid sweep simply retargets the last row.
export const ROW = '.navitem, .plrow';
export const GAP_IDS = ['nav', 'pllist'];   // the lists around the rows: moving across a gap keeps the highlight
export const PULL = 10;                      // px the highlight is pulled back toward where it came from
export const sign = n => n > 0 ? 1 : n < 0 ? -1 : 0;
/* +1 = travelling down the list, -1 = up. */
export const dirBetween = (fromTop, toTop) => sign(toTop - fromTop);
/* Entering from outside the list there is no previous row: use the way the pointer was moving, else the half of
   the row it came in through (top half = from above, so the highlight is thrown down). */
export function entryDir(y, top, height, lastY) {
 const dy = lastY == null ? 0 : y - lastY;
 return Math.abs(dy) >= 1 ? sign(dy) : y <= top + height / 2 ? 1 : -1;
}
/* A row's box as offsets inside the sidebar: left, right, top and bottom insets. */
export function boxOf(row, side) {
 const r = row.getBoundingClientRect(), s = side.getBoundingClientRect();
 return {l: r.left - s.left, r: s.right - r.right, t: r.top - s.top, b: s.bottom - r.bottom};
}
/* The box stretched back toward where the pointer came from (dir +1 came from above, -1 from below). */
export const pulled = (box, dir, by = PULL) => dir > 0 ? {...box, t: box.t - by} : {...box, b: box.b - by};

/* The controller works on whatever it is given, so tests can drive it with plain objects. */
export function createSling(side, hl, doc = document, reduced = motionReduced) {
 const st = {row: null, x: null, y: null};
 const apply = b => { for (const [k, v] of [['--sl', b.l], ['--sr', b.r], ['--st', b.t], ['--sb', b.b]]) hl.style.setProperty(k, v + 'px'); };
 const show = dir => { hl.className = 'sling on' + (dir > 0 ? ' dn' : dir < 0 ? ' up' : ''); };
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
   const dir = dirBetween(boxOf(st.row, side).t, box.t) || 1;
   show(dir); apply(box);
  } else {
   // First row (or reduced motion): appear in place, pulled out toward the side the pointer came from, and fade in.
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
 const move = e => { st.x = e.clientX; st.y = e.clientY; };
 const out = e => {
  if (e.pointerType === 'touch' || e.target.isConnected === false) return;   // a removed row says goodbye: ignore it
  const to = e.relatedTarget;
  if (!to || !side.contains(to)) { settle(); return; }          // left the sidebar (or the window)
  const from = rowOf(e.target);
  if (from && from === st.row && !rowOf(to) && !GAP_IDS.includes(to.id)) settle();   // onto the brand, a header, the rule...
 };
 // After the lists re-render or the window changes size, the row under the pointer is a new element or has moved.
 function sync() {
  if (!st.row) return;
  if (st.row.isConnected) { const b = boxOf(st.row, side); place(b, b, 0, true); return; }
  const el = st.x == null ? null : doc.elementFromPoint(st.x, st.y), row = rowOf(el);
  if (row && side.contains(row)) { st.row = row; const b = boxOf(row, side); place(b, b, 0, true); } else settle();
 }
 return {st, enter, over, move, out, sync, settle};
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
 window.addEventListener('resize', syncSling);
 side.classList.add('sling-on');   // from here the overlay draws the row hover; without it the plain row hover stays
}
