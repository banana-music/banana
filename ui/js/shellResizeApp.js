import {createResizer, RESIZE} from './shellResize.js';
import {zoomFactor} from './shellZoom.js';
import {motionReduced} from './motion.js';
import {flushSave, save, store} from './state.js';

/* Wires the supplied resize controllers to the shell grid vars and saved state. The sidebar width lives in
   --sidebar (default 240px) and the Now playing panel in --np (CSS default 340px, 300px at <=1440px). A saved
   or dragged width is written inline, so it wins at every window size; until then no inline width is written
   and the responsive CSS default stays live. */
export function initShellResize() {
 const doc = document, root = doc.documentElement;
 const leftHandle = doc.querySelector('#left-handle'), rightHandle = doc.querySelector('#right-handle');
 if (!leftHandle || !rightHandle) return null;
 const limits = RESIZE.limits;
 const readPx = (name, fallback) => {
  const cs = typeof getComputedStyle === 'function' ? getComputedStyle(root) : null;
  const raw = cs && typeof cs.getPropertyValue === 'function' ? cs.getPropertyValue(name) : '';
  const n = parseFloat(raw);
  return Number.isFinite(n) && n > 0 ? n : fallback;
 };
 const scale = () => zoomFactor(store.settings.zoom);
 let ready = false, syncing = false;
 const savedLeft = store.sidebarWidth, savedRight = store.panelWidth;
 const left = createResizer({
  handle: leftHandle, side: 'left', min: limits.left.min, max: limits.left.max,
  initial: savedLeft ?? readPx('--sidebar', limits.left.default),
  onWidth: w => { if (ready && !syncing) root.style.setProperty('--sidebar', w + 'px'); },
  onCommit: w => { store.sidebarWidth = Math.round(w); save(); flushSave(); },
  reducedMotion: () => motionReduced(), scale
 });
 const right = createResizer({
  handle: rightHandle, side: 'right', min: limits.right.min, max: limits.right.max,
  initial: savedRight ?? readPx('--np', limits.right.default),
  onWidth: w => { if (ready && !syncing) root.style.setProperty('--np', w + 'px'); },
  onCommit: w => { store.panelWidth = Math.round(w); save(); flushSave(); },
  reducedMotion: () => motionReduced(), scale
 });
 ready = true;
 if (savedLeft != null) root.style.setProperty('--sidebar', savedLeft + 'px');
 if (savedRight != null) root.style.setProperty('--np', savedRight + 'px');

 // The panel's CSS default changes at 1440px while no width is saved or dragged: follow it so the first drag
 // and the aria value start from the width that is really drawn.
 const mqDefault = typeof matchMedia === 'function' ? matchMedia('(max-width:1440px)') : null;
 const syncDefaults = () => {
  syncing = true;
  if (store.sidebarWidth == null) left.setWidth(readPx('--sidebar', limits.left.default));
  if (store.panelWidth == null) right.setWidth(readPx('--np', limits.right.default));
  syncing = false;
 };
 if (mqDefault && typeof mqDefault.addEventListener === 'function') mqDefault.addEventListener('change', syncDefaults);

 return {
  left, right, syncDefaults,
  destroy() {
   if (mqDefault && typeof mqDefault.removeEventListener === 'function') mqDefault.removeEventListener('change', syncDefaults);
   left.destroy(); right.destroy();
  }
 };
}
