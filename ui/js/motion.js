import {settleSongTransitions} from './player/songTransition.js';
import {store} from './state.js';

// Reduced motion: <html> carries .reduce-motion when the in-app "Reduce animations" setting is on or the
// operating system asks for less motion. Both are read live, so flipping either takes effect at once.
export const mqMotion = matchMedia('(prefers-reduced-motion: reduce)');
export const shouldReduce = (setting, osReduces) => !!setting || !!osReduces;
export function applyMotion() {
 const on = shouldReduce(store.settings.reduceMotion, mqMotion.matches);
 document.documentElement.classList.toggle('reduce-motion', on);
 // Turning reduced motion on mid-change settles running song transitions at once: cancel the Web
 // Animations and drop old-cover copies instead of leaving them frozen while the rest of the page is still.
 if (on) settleSongTransitions();
 return on;
}
export const motionReduced = () => document.documentElement.classList.contains('reduce-motion');
export function initMotion() {
 mqMotion.addEventListener('change', applyMotion);
 applyMotion();
}
