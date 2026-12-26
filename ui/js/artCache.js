import {hasOp, send} from './host.js';
import {$} from './ui/dom.js';
import {flashDone, isDone} from './views/settingsKit.js';
import {refreshSettings} from './views/settings.js';

/* Clear cache, in Settings under System. Banana empties the artwork cache and scans the folders again; the button turns while
   that scan runs and then shows a check. */
let asked = false, ran = false;
const redraw = () => { if ($('#settings').open) refreshSettings(); };
export function clearArtCache() {
 if (ran || !hasOp('clearArtCache')) return false;
 asked = true;
 send('clearArtCache');
 return true;
}
/* What the button shows, from whether a scan runs now: working, done, or its own icon. */
export function cacheState(scanning) {
 if (asked && scanning) ran = true;
 else if (ran) { asked = ran = false; flashDone('clearArtCache', redraw); }
 return ran ? 'working' : isDone('clearArtCache') ? 'done' : '';
}
