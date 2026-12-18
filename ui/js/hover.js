import {motionReduced} from './motion.js';
import {createTracker, CFG, motionFor} from './logic/pointerPredict.js';
import {ROW, sling as slingNow} from './slingshot.js';

// Predictive hover. The page watches how the pointer is moving, works out where it will be a few tens of
// milliseconds from now and, when that is over a hover surface, starts that surface's hover transition early (the
// `.hv` class, which every hover rule shares with `:hover`). When the approach is quick the transition also runs
// shorter and with a firmer ease-out. A slow pointer gets nothing: its hover is the stock CSS hover.
//
// Contract for a hover surface (so new components inherit all of it):
//  1. list `.thing.hv` beside `.thing:hover` in its hover rule (at the end of the selector list);
//  2. time its transition with the tokens `var(--t-fast)`, `var(--t)` and `var(--ease)`: the armed surface overrides
//     them through CSSOM custom properties, so everything inside it speeds up with it;
//  3. be in SURFACES (a class listed below) or carry the `data-hv` attribute. `data-hv="off"`, `.off`, a disabled or
//     aria-disabled control and anything inert or hidden are never armed.
// The sidebar rows are handled by the slingshot highlight instead: the predicted row is entered early and its
// throw and trail times follow the same speed (see rowMotion).
//
// What it never does: touch layout (only a class and three custom properties are written, and only on the one armed
// surface), run for touch pointers or while a button is held (seek and drag keep working), run with reduced motion,
// or keep a frame loop alive once the pointer is still.
export const SURFACES = '.card,.circ,.iconbtn,.circle,.btn,.roundbtn,.ctl,.plcard,.bigrow,.srctab,.pilltab,.heart,.plgroup-head,[data-hv]';
export const CLS = 'hv';
export const HOLD_MS = 50;        // the prediction may leave the armed surface this long (a gap, a wobble) before it is released
export const LINGER_MS = 360;     // the speed-adapted timing stays on a surface this long after it, so its leave transition matches
export const ROW_LEAD = 48;       // the sidebar highlight leads the pointer by this much (about a row), not by the whole projection
export const REQUERY_PX = 2;     // the hit test only runs again when the predicted point has moved this far
export const BASE = Object.freeze({fast: 0.14, t: 0.22, throw: 0.3, trail: 0.46});   // seconds, the same numbers as tokens.css

const secs = v => (Math.round(v * 1000) / 1000) + 's';

export function usable(el) {
 if (!el || !el.classList) return false;
 if (el.disabled || el.hidden || el.classList.contains('off')) return false;
 const attr = n => el.getAttribute ? el.getAttribute(n) : null;
 if (attr('aria-disabled') === 'true' || attr('data-hv') === 'off') return false;
 return !(el.closest && el.closest('[inert],[hidden]'));
}

/* Everything the controller touches comes in through `o`, so tests drive it with plain objects. */
export function createHover(o = {}) {
 const doc = o.doc || document;
 const raf = o.raf || (f => requestAnimationFrame(f)), caf = o.caf || (id => cancelAnimationFrame(id));
 const now = o.now || (() => performance.now());
 const reduced = o.reduced || motionReduced;
 const getSling = o.getSling || (() => slingNow);
 const cfg = o.cfg || CFG, base = o.base || BASE;
 const tr = createTracker(cfg);
 let frame = 0, armed = null, armedN = -1, armedRow = null, restore = null, hit0 = null, q = null, lastWant = 0, curRow = null, last = {x: 0, y: 0}, hl = null;
 const linger = new Map();     // surface -> time its timing override may go
 const hot = new Set();        // every surface the real pointer is in (a control inside a card puts both here) and whose timing was adapted
 const ls = [];                // [target, type, fn, options]: everything to undo in destroy()
 const on = (target, type, fn, opt) => { target.addEventListener(type, fn, opt); ls.push([target, type, fn, opt]); };

 const side = () => doc.querySelector('.side');
 const surfaceOf = el => {
  if (!el || !el.closest) return null;
  const row = el.closest(ROW);
  if (row) { const sd = side(); return sd && getSling() && sd.contains(row) ? {kind: 'row', el: row} : null; }
  const s = el.closest(SURFACES);
  return s && usable(s) ? {kind: 'hv', el: s} : null;
 };
 const hovered = el => !!(el && el.matches && el.matches(':hover'));

 /* ---- the three timing custom properties, on one surface ---- */
 const clearVars = el => { const st = el.style; if (st) { st.removeProperty('--t-fast'); st.removeProperty('--t'); st.removeProperty('--ease'); } };
 function setVars(el, m) {
  if (m.k >= 1) { clearVars(el); return; }                 // a slow approach is the stock timing, not an override
  const st = el.style;
  st.setProperty('--t-fast', secs(base.fast * m.k)); st.setProperty('--t', secs(base.t * m.k));
  if (m.ease) st.setProperty('--ease', m.ease); else st.removeProperty('--ease');
 }
 /* The sidebar highlight's own times; the overlay is created by slingshot.js. */
 function rowMotion(m) {
  hl = hl && hl.isConnected !== false ? hl : doc.querySelector('.side .sling');
  if (!hl || !hl.style) return;
  if (m.k >= 1) { hl.style.removeProperty('--t-throw'); hl.style.removeProperty('--t-trail'); return; }
  hl.style.setProperty('--t-throw', secs(base.throw * m.k)); hl.style.setProperty('--t-trail', secs(base.trail * m.k));
 }

 /* ---- arming ---- */
 function lingerAdd(el, t) { if (el) linger.set(el, t + LINGER_MS); }
 function armHv(el, m, t) {
  if (armed && armed !== el) disarmHv(t);
  lastWant = t;
  if (armed === el) { if (armedN !== m.n) { armedN = m.n; setVars(el, m); } return; }   // only a real change of speed class rewrites the timing
  linger.delete(el);
  armed = el; armedN = m.n;
  setVars(el, m);
  el.classList.add(CLS);
 }
 function disarmHv(t) {
  if (!armed) return;
  const el = armed; armed = null;
  el.classList.remove(CLS); lingerAdd(el, t == null ? now() : t);
 }
 function armRow(row, p, m) {
  const sl = getSling();
  if (!sl || row === sl.st.row) return;
  if (!armedRow) restore = sl.st.row;
  armedRow = row;
  rowMotion(m);
  sl.enter(row, p.y, last.y);
 }
 /* Put the highlight back where the real pointer says it belongs. */
 function disarmRow() {
  if (!armedRow) return;
  armedRow = null;
  const sl = getSling(), sd = side();
  if (!sl) { restore = null; rowMotion({k: 1}); return; }
  const home = curRow && curRow.isConnected !== false && hovered(curRow) ? curRow : sd && hovered(sd) && restore && restore.isConnected !== false ? restore : null;
  restore = null;
  // With a row to go back to, the pointer is in the sidebar and its own exit clears the times; with none, nothing holds them.
  if (home) { if (home !== sl.st.row) sl.enter(home, last.y, last.y); } else { sl.settle(); rowMotion({k: 1}); }
 }
 function release() {
  disarmHv(); disarmRow();
  for (const el of linger.keys()) clearVars(el);
  linger.clear();
  for (const el of hot) clearVars(el);                      // the surface under the pointer too: its hover stays, its adapted timing goes
  hot.clear();
  rowMotion({k: 1});                                         // and the sidebar highlight's times
  hit0 = null; q = null;
 }
 function cancelAll() {
  tr.reset();
  if (frame) { caf(frame); frame = 0; }
  release();
 }

 /* ---- the frame: all reads first, then all writes ---- */
 function tick(ts) {
  frame = 0;
  if (reduced()) { release(); return; }
  const t = Math.max(ts, 0), p = tr.predict(t);
  // read phase: the hit test at the predicted point (only when that point has moved)
  let hit = null;
  if (p.look > 0) {
   if (!q || Math.hypot(p.x - q.x, p.y - q.y) >= REQUERY_PX || (hit0 && hit0.el.isConnected === false)) {
    q = {x: p.x, y: p.y};
    const el = doc.elementFromPoint(p.x, p.y), sd = side();
    hit0 = surfaceOf(el);
    // The sidebar rows are packed tight and its highlight throws between them: heading into it, the pointer is
    // aimed at about one row ahead (ROW_LEAD), not at the whole projection, which would step over the next row.
    if (sd && getSling() && el && (el === sd || sd.contains(el)) && p.dist > ROW_LEAD) {
     const k = ROW_LEAD / p.dist;
     hit0 = surfaceOf(doc.elementFromPoint(last.x + (p.x - last.x) * k, last.y + (p.y - last.y) * k));
    }
   }
   hit = hit0;
  } else { q = null; hit0 = null; }
  const m = motionFor(p.speed, cfg);
  // write phase
  // A prediction that wobbles off its target (or crosses a gap) is held for HOLD_MS before the target is released;
  // a different target replaces it at once.
  // The hold only covers a pointer that is still reporting; once it has stopped, nothing is waited for.
  const hold = p.age <= cfg.grace ? HOLD_MS : 0;
  if (hit && hit.kind === 'row') {
   disarmHv(t); lastWant = t; armRow(hit.el, p, m);
  } else {
   if (armedRow && (hit || t - lastWant > hold)) disarmRow();
   if (hit && !hovered(hit.el)) armHv(hit.el, m, t);
   else if (hit || (armed && t - lastWant > hold)) disarmHv(t);
  }
  if (hit && hit.el === armed) lastWant = t;
  for (const [el, until] of linger) if (t >= until && el !== armed) { clearVars(el); linger.delete(el); }
  for (const el of hot) if (el.isConnected === false) hot.delete(el);       // a surface the page removed under the pointer
  if (tr.active(t) || linger.size) frame = raf(tick);
 }
 const wake = () => { if (!frame) frame = raf(tick); };

 /* ---- events ---- */
 const pointerOk = e => e.pointerType === 'mouse' || e.pointerType === 'pen';
 function onMove(e) {
  if (!pointerOk(e)) return;
  if (e.buttons) { if (tr.state.has || armed || armedRow) cancelAll(); return; }   // a held button is a drag or a seek, never a hover approach
  if (reduced()) { if (armed || armedRow || linger.size || tr.state.has) cancelAll(); return; }
  last = {x: e.clientX, y: e.clientY};
  tr.push(e.clientX, e.clientY, e.timeStamp > 0 ? e.timeStamp : now());
  wake();
 }
 function onOver(e) {
  if (!pointerOk(e)) return;
  const h = surfaceOf(e.target);
  if (!h) return;                                           // a gap: the next frame decides what the prediction still wants
  const t = now();
  if (h.kind === 'row') {
   if (armedRow && armedRow !== h.el) armedRow = null;     // the highlight already went to the row the pointer really entered
   else if (armedRow === h.el) { armedRow = null; restore = null; }
   curRow = h.el; disarmHv(t);
   if (!reduced()) rowMotion(motionFor(tr.speedAt(t), cfg));
   return;
  }
  linger.delete(h.el);
  if (reduced()) { clearVars(h.el); return; }              // no motion: the stock hover, instantly, and nothing to track
  hot.add(h.el);
  if (armed === h.el) { armed = null; h.el.classList.remove(CLS); return; }   // :hover takes over from the early class, with no change on screen
  setVars(h.el, motionFor(tr.speedAt(t), cfg));
 }
 function onOut(e) {
  if (!pointerOk(e)) return;
  const to = e.relatedTarget;
  const from = surfaceOf(e.target);
  // A surface is left when the pointer goes somewhere it does not contain. Going into a control inside a card leaves the
  // control's neighbours but not the card; leaving both at once leaves both.
  for (const el of hot) if (!(to && el.contains && el.contains(to))) { hot.delete(el); lingerAdd(el, now()); wake(); }
  if (from && from.kind === 'row' && from.el === curRow && !(to && from.el.contains && from.el.contains(to))) { curRow = null; if (!armedRow) rowMotion({k: 1}); }
  if (!to) cancelAll();                                     // the pointer left the window
 }
 const stop = () => cancelAll();

 on(doc, 'pointermove', onMove, {passive: true});
 on(doc, 'pointerover', onOver);
 on(doc, 'pointerout', onOut);
 on(doc, 'pointerdown', stop, {passive: true});
 on(doc, 'pointercancel', stop);
 on(doc, 'keydown', stop);
 on(doc, 'visibilitychange', () => { if (doc.visibilityState === 'hidden' || doc.hidden === true) cancelAll(); });   // no frames for a page nobody sees
 on(doc, 'wheel', stop, {passive: true, capture: true});
 on(doc, 'scroll', stop, {passive: true, capture: true});
 if (o.win) { on(o.win, 'blur', stop); }

 function destroy() {
  cancelAll();
  for (const [target, type, fn, opt] of ls) target.removeEventListener(type, fn, opt);
  ls.length = 0;
 }
 return {destroy, tick, tracker: tr, state: () => ({armed, armedRow, frame, linger: linger.size, hot: hot.size})};
}

export let hover = null;
/* Starts only where the page can run it: pointer events, rAF and a hit test. Anything less keeps the plain CSS hover. */
export function initHover() {
 if (hover || typeof PointerEvent === 'undefined' || typeof requestAnimationFrame !== 'function' || typeof document.elementFromPoint !== 'function') return null;
 hover = createHover({win: window});
 return hover;
}
