import {settleSongTransitions} from './player/songTransition.js';
import {store} from './state.js';

// Reduced motion: <html> carries .reduce-motion when the in-app "Reduce animations" setting is on or the
// operating system asks for less motion. Both are read live, so flipping either takes effect at once.
export const mqMotion = matchMedia('(prefers-reduced-motion: reduce)');
export const shouldReduce = (setting, osReduces) => !!setting || !!osReduces;
/* Script-driven animations (Web Animations, timers) are not stopped by the CSS rules: whoever runs one registers here and
   settles it at once when reduced motion turns on, from either the setting or the OS. */
const settlers = new Set(), watchers = new Set();
export function whenMotionReduced(f) { settlers.add(f); }
/* For what also starts again by itself once motion is back. */
export function whenMotionChanges(f) { watchers.add(f); }
export function applyMotion() {
 const was = motionReduced();
 const on = shouldReduce(store.settings.reduceMotion, mqMotion.matches);
 document.documentElement.classList.toggle('reduce-motion', on);
 // Turning reduced motion on mid-change settles running song transitions at once: cancel the Web
 // Animations and drop old-cover copies instead of leaving them frozen while the rest of the page is still.
 if (on) settleSongTransitions();
 if (on && !was) for (const f of settlers) f();
 if (on !== was) for (const f of watchers) f();
 return on;
}
export const motionReduced = () => document.documentElement.classList.contains('reduce-motion');
export function initMotion() {
 mqMotion.addEventListener('change', applyMotion);
 applyMotion();
}
