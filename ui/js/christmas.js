/* ---------- The Christmas theme's extras (logic/christmas.js, styles/christmas.css) ----------
   Colors come like any theme's. This adds what colors can't: the Christmas logo in the sidebar and the falling snow
   behind the main area and full screen. Leaving the theme takes all of it away. */
import {$} from './ui/dom.js';

/* The medium cut of assets/brand/seasonal/christmas-ice/logo/svg/banana-medium-frozen.svg, as it is there. */
const FROZEN_MEDIUM = '<defs><linearGradient id="bn-ice-m" gradientUnits="userSpaceOnUse" x1="0" y1="28" x2="0" y2="80"><stop offset="0" stop-color="#A8DCFF"/><stop offset="0.5" stop-color="#6EC1F5"/><stop offset="1" stop-color="#2F7FD0"/></linearGradient></defs><rect x="16" y="62" width="8" height="18" rx="4" fill="url(#bn-ice-m)"/><rect x="29.3" y="49.75" width="8" height="22.1" rx="4" fill="url(#bn-ice-m)"/><rect x="42.7" y="33.4" width="8" height="31.05" rx="4" fill="url(#bn-ice-m)"/><rect x="56" y="28" width="8" height="34" rx="4" fill="url(#bn-ice-m)"/><rect x="69.3" y="33.4" width="8" height="31.05" rx="4" fill="url(#bn-ice-m)"/><rect x="82.7" y="49.75" width="8" height="22.1" rx="4" fill="url(#bn-ice-m)"/><rect x="96" y="62" width="8" height="18" rx="4" fill="url(#bn-ice-m)"/><path d="M16 66A4 4 0 0 1 24 66V68H16Z" fill="#FFFFFF"/><path d="M29.3 53.75A4 4 0 0 1 37.3 53.75V55.75H29.3Z" fill="#FFFFFF"/><path d="M42.7 37.4A4 4 0 0 1 50.7 37.4V39.4H42.7Z" fill="#FFFFFF"/><path d="M56 32A4 4 0 0 1 64 32V34H56Z" fill="#FFFFFF"/><path d="M69.3 37.4A4 4 0 0 1 77.3 37.4V39.4H69.3Z" fill="#FFFFFF"/><path d="M82.7 53.75A4 4 0 0 1 90.7 53.75V55.75H82.7Z" fill="#FFFFFF"/><path d="M96 66A4 4 0 0 1 104 66V68H96Z" fill="#FFFFFF"/>';

/* The bars of the logo while music plays: snow, then the ice of the still one from top to bottom (playingMark.js). */
export const ICE = [[0, '#FFFFFF'], [.18, '#FFFFFF'], [.18, '#A8DCFF'], [.58, '#6EC1F5'], [1, '#2F7FD0']];

let on = false, yellow = null, still = false, watch = null;

const snow = () => {
 const el = document.createElement('div');
 el.className = 'xmas-snow';
 el.setAttribute('aria-hidden', 'true');
 el.innerHTML = '<i></i><i></i><i></i>';
 return el;
};

// Only real page elements: the tests' stand-in page has none of this.
const real = el => !!el && typeof el.insertBefore === 'function';

function place() {
 const app = $('#app'), main = $('#main'), fs = $('#fs');
 if (real(app) && real(main) && !app.querySelector(':scope>.xmas-snow')) app.insertBefore(snow(), main);
 // Full screen draws itself anew each time it opens, so its snow goes in after the moving background each time.
 const bg = real(fs) ? fs.querySelector(':scope>.fs-bg') : null;
 if (bg && !fs.querySelector(':scope>.xmas-snow')) bg.after(snow());
}

/* Called with every theme change (themes.js). Does nothing while the answer stays the same. */
export function setChristmas(next) {
 next = !!next;
 if (next === on || typeof document === 'undefined') return;
 on = next;
 const mark = document.querySelector('.bn-brand__mark');
 if (on) {
  if (real(mark)) { yellow = mark.innerHTML; mark.innerHTML = FROZEN_MEDIUM; }
  place();
  const fs = $('#fs');
  if (real(fs) && typeof MutationObserver === 'function') { watch = new MutationObserver(place); watch.observe(fs, {childList: true}); }
 } else {
  watch?.disconnect();
  watch = null;
  if (real(mark) && yellow !== null) mark.innerHTML = yellow;
  yellow = null;
  if (typeof document.querySelectorAll === 'function') for (const el of document.querySelectorAll('.xmas-snow')) el.remove();
 }
 sync();
}

/* The snow stands still while nobody can see it: hidden in the tray, minimized or behind the lock screen. Reduce
   animations stops it in the stylesheet. */
function sync() {
 const hidden = still || document.visibilityState === 'hidden';
 document.documentElement.classList.toggle('xmas-still', on && hidden);
}
if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') {
 document.addEventListener('visibilitychange', sync);
 document.addEventListener('banana:tray-hidden', () => { still = true; sync(); });
 document.addEventListener('banana:tray-shown', () => { still = false; sync(); });
}
