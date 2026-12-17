import {store} from './state.js';

// Reduced motion: <html> carries .reduce-motion when the in-app "Reduce animations" setting is on or the
// operating system asks for less motion. Both are read live, so flipping either takes effect at once.
export const mqMotion = matchMedia('(prefers-reduced-motion: reduce)');
export const shouldReduce = (setting, osReduces) => !!setting || !!osReduces;
export function applyMotion() {
 const on = shouldReduce(store.settings.reduceMotion, mqMotion.matches);
 document.documentElement.classList.toggle('reduce-motion', on);
 return on;
}
export const motionReduced = () => document.documentElement.classList.contains('reduce-motion');
export function initMotion() {
 mqMotion.addEventListener('change', applyMotion);
 applyMotion();
}
