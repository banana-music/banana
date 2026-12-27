import {A} from '../host.js';
import {clamp, fmt} from '../logic/util.js';
import {isMacPlatform} from '../shortcuts.js';
import {S, curSong, position, setSeekDrag} from '../state.js';
import {$} from '../ui/dom.js';
import {renderVolume, setSeekPreview, tickProgress} from './bar.js';

/* ---------- Seek and volume sliders (playbar handoff) ----------
   Both sliders are role=slider elements, not native range inputs, so they can wake up on hover and drag (playbar.css).
   Behaviour, as the handoff specifies it:
   - press anywhere on the slider to jump there, then drag; the pointer is captured, so the drag goes on outside the bar
     and the value is clamped to 0..100%; release ends the drag;
   - while the seek bar is dragged the time shows the dragged time and the playing clock does not move forward (seekDrag
     in state.js freezes position() and ignores host snapshots); the host hears the drag as seekPreview and the release as
     one seek; a cancelled drag sends seekCancel;
   - the seek bubble follows the pointer on hover and the drag; arrows move the seek bar by 5 s and the volume by 5%;
   - while the volume is dragged its fill has no transition (the .is-drag-vol class on the bar).
   - a drag talks to the host only when the value changes: the seek preview when the rounded second changes, the volume when
     the rounded percent changes, and never more often than every 40 ms (a hand that shakes across a rounding edge would
     otherwise send a message per pointer event; the bridge allows 240 messages at once, then 120 a second, and drops the
     rest silently); the release always sends its one final seek or volume, so the host and the page cannot end up apart.
   Everything works with the pointer, the keyboard and a touch screen; reduced motion only removes the animations. */
export const SEEK_STEP_MS = 5000, VOLUME_STEP = 5;
/* The share (0..1) of the slider's width at a pointer x. Pointer events and boxes are both in visual pixels, so CSS zoom
   cancels out. */
export function fraction(el, clientX) {
 const r = el.getBoundingClientRect();
 return r.width > 0 ? clamp((clientX - r.left) / r.width, 0, 1) : 0;
}
const durationMs = () => { const s = curSong(); return s ? s.durationMs || 0 : 0; };
const disabled = el => el.getAttribute('aria-disabled') === 'true';
const bar = () => $('#bar');
// The bar carries is-drag-seek / is-drag-vol (playbar.css); the slider itself carries is-drag, which the full-screen view and the
// mini player style the same way.
const mark = (cls, on, el) => { const b = bar(); if (b && b.classList) b.classList.toggle(cls, on); if (el && el.classList) el.classList.toggle('is-drag', on); };

/* ---------- Seek ---------- */
const bubbleOf = el => el && el.id === 'seek' ? $('#seek .bubble') : el && typeof el.querySelector === 'function' ? el.querySelector('.bubble') : null;
function showBubble(el, f, ms) {
 const b = bubbleOf(el); if (!b) return;
 // Replacing the text node on every move forces a much larger style update.
 if (b.hidden) b.hidden = false;
 b.style.left = (f * 100) + '%';
 const time = fmt(ms);
 if (!b.firstChild) b.textContent = time;
 else if (b.firstChild.data !== time) b.firstChild.data = time;
}
export function hideBubble(el) { const b = bubbleOf(el || $('#seek')); if (b) b.hidden = true; }
function seekTo(el, f, send) {
 const ms = Math.round(f * durationMs());
 setSeekPreview(ms); tickProgress(); showBubble(el, f, ms);
 if (send) A.seekPreview(ms);
 return ms;
}
/* The last value a drag sent to the host (null outside a drag); a pointer that moves within one second or percent sends nothing. */
export const SEND_GAP_MS = 40;
let sentSecond = null, sentPercent = null, sentAt = 0;
const due = () => { const t = performance.now(); if (t - sentAt < SEND_GAP_MS) return false; sentAt = t; return true; };
const seek = {
 start(el, f) { if (!durationMs()) return false; setSeekDrag(true); mark('is-drag-seek', true, el); sentSecond = Math.round(f * durationMs() / 1000); sentAt = performance.now(); seekTo(el, f, true); return true; },
 move(el, f) { const sec = Math.round(f * durationMs() / 1000); const send = sec !== sentSecond && due(); if (send) sentSecond = sec; seekTo(el, f, send); },
 end(el, f) { sentSecond = null; const ms = Math.round(f * durationMs()); setSeekPreview(null); setSeekDrag(false); mark('is-drag-seek', false, el); hideBubble(el); A.seek(ms); tickProgress(); },
 cancel(el) { sentSecond = null; setSeekPreview(null); setSeekDrag(false); mark('is-drag-seek', false, el); hideBubble(el); A.seekCancel(); tickProgress(); },
 hover(el, f) { if (durationMs()) showBubble(el, f, Math.round(f * durationMs())); },
 leave(el) { hideBubble(el); },
 key(e) {
  const dur = durationMs(); if (!dur) return false;
  const to = {ArrowRight: position() + SEEK_STEP_MS, ArrowUp: position() + SEEK_STEP_MS, ArrowLeft: position() - SEEK_STEP_MS, ArrowDown: position() - SEEK_STEP_MS, Home: 0, End: dur}[e.key];
  if (to === undefined) return false;
  A.seek(clamp(to, 0, dur)); tickProgress();
  return true;
 }
};

/* ---------- Volume ---------- */
const volume = {
 start(el, f) { mark('is-drag-vol', true, el); sentPercent = Math.round(f * 100); sentAt = performance.now(); A.volume(f * 100, false); return true; },
 move(el, f) { const pct = Math.round(f * 100), send = pct !== sentPercent && due(); if (send) sentPercent = pct; A.volume(f * 100, false, !send); },
 end(el, f) { sentPercent = null; A.volume(f * 100, false); mark('is-drag-vol', false, el); },
 cancel(el) { sentPercent = null; mark('is-drag-vol', false, el); renderVolume(); },
 hover() {}, leave() {},
 key(e) {
  const to = {ArrowRight: S.volume + VOLUME_STEP, ArrowUp: S.volume + VOLUME_STEP, ArrowLeft: S.volume - VOLUME_STEP, ArrowDown: S.volume - VOLUME_STEP, Home: 0, End: 100}[e.key];
  if (to === undefined) return false;
  A.volume(clamp(to, 0, 100), false);
  return true;
 }
};
const KINDS = {seek, vol: volume};
/* The bar's two sliders are found by id; the full-screen view and the mini player carry data-slider="seek" or "vol" on theirs and
   run the very same code. */
const SLIDERS = '#seek,#vol,[data-slider]';
const sliderOf = t => t && typeof t.closest === 'function' ? t.closest(SLIDERS) : null;
const kindOf = el => KINDS[el.dataset && el.dataset.slider ? el.dataset.slider : el.id];

/* ---------- Pointer and keyboard wiring ---------- */
let drag = null;
function finish(e, how) {
 if (!drag || (e && e.pointerId !== undefined && e.pointerId !== drag.pointerId)) return;
 const d = drag; drag = null;
 if (d.el.releasePointerCapture) { try { d.el.releasePointerCapture(d.pointerId); } catch { /* already released */ } }
 if (how === 'end') d.kind.end(d.el, fraction(d.el, e.clientX)); else d.kind.cancel(d.el);
}
export function initSliders(doc = document) {
 doc.addEventListener('pointerdown', e => {
  // Control+click is the right button on a Mac: it opens a menu and must not seek or change the volume.
  if (e.ctrlKey && isMacPlatform()) return;
  const el = sliderOf(e.target); if (!el || drag || disabled(el)) return;
  if (e.pointerType === 'mouse' && e.button !== 0) return;
  const kind = kindOf(el); if (!kind) return;
  e.preventDefault();
  if (typeof el.focus === 'function') el.focus({preventScroll: true});
  if (!kind.start(el, fraction(el, e.clientX))) return;
  drag = {el, kind, pointerId: e.pointerId};
  if (el.setPointerCapture) { try { el.setPointerCapture(e.pointerId); } catch { /* the pointer is gone */ } }
 });
 doc.addEventListener('pointermove', e => {
  if (drag) { if (e.pointerId === drag.pointerId) drag.kind.move(drag.el, fraction(drag.el, e.clientX)); return; }
  if (e.pointerType === 'touch') return;
  const el = sliderOf(e.target);
  if (el && kindOf(el) === seek && !disabled(el)) seek.hover(el, fraction(el, e.clientX));
 });
 doc.addEventListener('pointerup', e => finish(e, 'end'));
 doc.addEventListener('pointercancel', e => finish(e, 'cancel'));
 // A captured pointer that is lost without an up (the window lost focus, the element left the page) ends the drag as a cancel.
 doc.addEventListener('lostpointercapture', e => finish(e, 'cancel'));
 doc.addEventListener('pointerout', e => { const el = !drag ? sliderOf(e.target) : null; if (el && kindOf(el) === seek && el !== sliderOf(e.relatedTarget)) seek.leave(el); });
 doc.addEventListener('keydown', e => {
  const el = sliderOf(e.target); if (!el || disabled(el) || e.altKey || e.ctrlKey || e.metaKey) return;
  const kind = kindOf(el); if (kind && kind.key(e)) { e.preventDefault(); e.stopPropagation(); }
 });
}
