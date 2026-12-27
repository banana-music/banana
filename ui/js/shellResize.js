/*
 * Banana: resizable sidebars with a rubber-band edge (framework-neutral, plain DOM).
 *
 * One resizer per divider:
 *   - left sidebar:      side 'left',  min 200, max 360, default 240
 *   - right panel:       side 'right', min 300, max 440, default 340
 *
 * Markup each divider needs (the handle sits over the divider line, above the content):
 *   <div class="rz-handle" role="separator" aria-orientation="vertical" tabindex="0">
 *     <span class="rz-pill"></span>
 *   </div>
 *   Copy the CSS from SPEC.md ("CSS") or from demo.html.
 *
 * Usage:
 *   const left = createResizer({
 *     handle: document.querySelector('#left-handle'),
 *     side: 'left', min: 200, max: 360, initial: savedLeft ?? 240,
 *     onWidth: (w) => root.style.setProperty('--left-w', w + 'px'),   // live, every frame
 *     onCommit: (w) => saveSetting('leftWidth', w),                   // once, after release + spring
 *     reducedMotion: () => settings.reduceAnimations,
 *   });
 *   // later: left.setWidth(280) / left.destroy()
 */

import {isMacPlatform} from './shortcuts.js';

export const RESIZE = {
  handleWidth: 14,            // invisible hit area, centered on the divider line
  rubber: { max: 28, falloff: 90 },   // shown overshoot = max * (1 - e^(-pulled / falloff)), in px
  springBack: { duration: 420, easing: [0.34, 1.56, 0.64, 1] },   // cubic-bezier, overshoots then settles
  keyboardStep: 16,
  limits: {
    left:  { min: 200, max: 360, default: 240 },
    right: { min: 300, max: 440, default: 340 },
  },
};

export function prefersReducedMotion(appSetting) {
  if (typeof appSetting === 'boolean') return appSetting;
  return typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/** How far past a limit the edge is drawn, for a pointer that has been pulled `pulled` px past it. */
export function rubberBand(pulled, { max = RESIZE.rubber.max, falloff = RESIZE.rubber.falloff } = {}) {
  return pulled <= 0 ? 0 : max * (1 - Math.exp(-pulled / falloff));
}

/** Width to draw for a raw (unclamped) width while dragging. */
export function rubberWidth(raw, min, max) {
  if (raw < min) return min - rubberBand(min - raw);
  if (raw > max) return max + rubberBand(raw - max);
  return raw;
}

// cubic-bezier(x1, y1, x2, y2) as a function of progress t in [0, 1]
export function bezier([x1, y1, x2, y2]) {
  const cx = 3 * x1, bx = 3 * (x2 - x1) - cx, ax = 1 - cx - bx;
  const cy = 3 * y1, by = 3 * (y2 - y1) - cy, ay = 1 - cy - by;
  const sx = (t) => ((ax * t + bx) * t + cx) * t;
  const sy = (t) => ((ay * t + by) * t + cy) * t;
  const dx = (t) => (3 * ax * t + 2 * bx) * t + cx;
  return (x) => {
    let t = x;
    for (let i = 0; i < 8; i++) { const e = sx(t) - x; const d = dx(t); if (Math.abs(e) < 1e-5 || Math.abs(d) < 1e-6) break; t -= e / d; }
    return sy(Math.min(1, Math.max(0, t)));
  };
}

export function createResizer({ handle, side, min, max, initial, onWidth, onCommit, reducedMotion = () => prefersReducedMotion(), scale = () => 1 }) {
  let width = Math.min(max, Math.max(min, initial ?? min));
  let drawn = width;   // where the edge is on screen right now (differs while a spring-back runs)
  let drag = null;
  let anim = 0;
  const ease = bezier(RESIZE.springBack.easing);

  const draw = (w) => { drawn = w; onWidth(w); handle.setAttribute('aria-valuenow', String(Math.round(w))); };
  const stopAnim = () => { if (anim) cancelAnimationFrame(anim); anim = 0; };

  function springTo(from, to) {
    stopAnim();
    if (reducedMotion() || from === to) { width = to; draw(to); onCommit && onCommit(to); return; }
    const t0 = performance.now(), dur = RESIZE.springBack.duration;
    const tick = (now) => {
      const p = Math.min(1, (now - t0) / dur);
      draw(from + (to - from) * ease(p));
      if (p < 1) anim = requestAnimationFrame(tick);
      else { anim = 0; width = to; draw(to); onCommit && onCommit(to); }
    };
    anim = requestAnimationFrame(tick);
  }

  function onDown(e) {
    // Control+click is the right button on a Mac.
    if (e.button !== 0 || e.ctrlKey && isMacPlatform()) return;
    e.preventDefault();
    stopAnim();
    handle.setPointerCapture(e.pointerId);
    // A new drag during a spring-back starts from where the edge is drawn, not from the limit it was heading to.
    drag = { x0: e.clientX, w0: drawn, id: e.pointerId, shown: drawn, moved: false };
    handle.classList.add('is-dragging');
    document.documentElement.classList.add('rz-active');   // cursor + no text selection everywhere
  }
  function onMove(e) {
    if (!drag || e.pointerId !== drag.id) return;
    if (e.clientX !== drag.x0) drag.moved = true;
    if (!drag.moved) return;
    const dx = (e.clientX - drag.x0) / (scale() || 1);
    const raw = side === 'left' ? drag.w0 + dx : drag.w0 - dx;
    drag.shown = rubberWidth(raw, min, max);
    if (raw >= min && raw <= max) width = raw;
    draw(drag.shown);
  }
  function onUp(e) {
    if (!drag || e.pointerId !== drag.id) return;
    const shown = drag.shown, moved = drag.moved;
    drag = null;
    handle.classList.remove('is-dragging');
    document.documentElement.classList.remove('rz-active');
    // A click without dragging changes nothing: do not pin a responsive 300/340 default or commit again.
    // If the press interrupted a spring-back, let that spring finish from where it was drawn.
    if (!moved) { if (drawn !== width) springTo(drawn, width); return; }
    const target = Math.min(max, Math.max(min, shown));
    width = target;
    springTo(shown, target);   // past a limit: springs back; inside: commits at once
  }
  function onKey(e) {
    const step = RESIZE.keyboardStep * (e.shiftKey ? 4 : 1);
    const grow = side === 'left' ? 'ArrowRight' : 'ArrowLeft';
    const shrink = side === 'left' ? 'ArrowLeft' : 'ArrowRight';
    let w = null;
    if (e.key === grow) w = width + step;
    else if (e.key === shrink) w = width - step;
    else if (e.key === 'Home') w = min;
    else if (e.key === 'End') w = max;
    if (w == null) return;
    e.preventDefault();
    w = Math.min(max, Math.max(min, w));
    if (w === width) return;
    stopAnim(); width = w; draw(w); onCommit && onCommit(w);
  }

  handle.setAttribute('aria-valuemin', String(min));
  handle.setAttribute('aria-valuemax', String(max));
  handle.addEventListener('pointerdown', onDown);
  handle.addEventListener('pointermove', onMove);
  handle.addEventListener('pointerup', onUp);
  handle.addEventListener('pointercancel', onUp);
  handle.addEventListener('lostpointercapture', onUp);
  handle.addEventListener('keydown', onKey);
  draw(width);

  return {
    get width() { return width; },
    setWidth(w) { stopAnim(); width = Math.min(max, Math.max(min, w)); draw(width); },
    destroy() {
      stopAnim();
      handle.removeEventListener('pointerdown', onDown); handle.removeEventListener('pointermove', onMove);
      handle.removeEventListener('pointerup', onUp); handle.removeEventListener('pointercancel', onUp);
      handle.removeEventListener('lostpointercapture', onUp); handle.removeEventListener('keydown', onKey);
    },
  };
}
