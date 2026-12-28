/* ---------- The Now playing panel slides out and in ----------
   The grid's last column moves between 0 and the panel's width in one transition, so the middle of the window grows and
   shrinks with it. The panel itself keeps its full width the whole time and is cut off at the window's edge, so nothing
   in it wraps or changes size on the way. Only a change the listener makes moves: not Banana's start, a resize past the
   narrow width or the divider. With reduced motion it switches at once, as before. A press in the middle of the
   movement turns it around from where it is, because a CSS transition starts from the value it has reached.
   Closing: the panel can't be clicked or reached with Tab (inert) from the first frame, and display:none comes at the
   end. The end is the grid's own transitionend, with a timer behind it for a transition that never runs. */
import {motionReduced} from './motion.js';
import {NP_NARROW} from './player/nowplaying.js';
import {$} from './ui/dom.js';

/* The same as layout.css: open with the search panel's 220 ms, close a little faster, both on MOTION.ease. */
export const PANEL_OPEN_MS = 220;
export const PANEL_CLOSE_MS = 170;
/* Longer than either movement. Only reached when no transitionend comes. */
const SETTLE_LATE_MS = 2000;
let shown = null;
let timer = 0;
let watched = null;

const app = () => $('#app');
const panel = () => $('#np');

function settle(a, on, moved = false) {
 clearTimeout(timer);
 timer = 0;
 a.classList.remove('np-moving');
 a.classList.toggle('np-gone', !on);
 // On the search page the panel's own entrance (findPanel) would start now, right after the slide brought it in.
 const p = moved && on ? panel() : null;
 for (const x of (p && typeof p.getAnimations === 'function' ? p.getAnimations() : [])) if (x.animationName === 'findPanel') x.finish();
}

function watch(a) {
 if (watched === a) return;
 watched = a;
 a.addEventListener('transitionend', e => {
  if (e.target === a && e.propertyName === 'grid-template-columns' && a.classList.contains('np-moving')) settle(a, shown, true);
 });
}

/* Shows or hides the panel. The first call, at start, never moves. */
export function setPanelShown(on) {
 const a = app(), p = panel();
 if (!a || !p) return;
 watch(a);
 const first = shown === null;
 if (shown === on && !first) return;
 shown = on;
 const narrow = typeof matchMedia === 'function' && matchMedia(NP_NARROW).matches;
 // Focus in the panel that closes, or on a top bar button that the panel covers in a narrow window, goes to the arrow.
 const lost = !on ? '#np' : narrow ? '#topbar .help, #topbar .gear' : null;
 if (!first && lost && document.activeElement?.closest?.(lost)) $('#npBtn').focus({preventScroll: true});
 if ('inert' in p) p.inert = !on;
 // A narrow window gives the panel no column to grow: it opens over the page (responsive.css).
 const still = first || motionReduced() || narrow || !!document.hidden;
 if (still) {
  a.classList.toggle('no-np', !on);
  settle(a, on);
  return;
 }
 if (on && a.classList.contains('np-gone')) {
  // Back in the layout at zero width first, so the column has something to grow from.
  a.classList.remove('np-gone');
  void a.offsetWidth;
 }
 a.classList.add('np-moving');
 a.classList.toggle('no-np', !on);
 clearTimeout(timer);
 timer = setTimeout(() => settle(a, on, true), SETTLE_LATE_MS);
}

