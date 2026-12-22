/* The mark of an Up next song that Banana added by itself (Autoplay or a search pick's related songs): a small sparkle
   after the artist, and a tooltip over the row after a short wait on hover or keyboard focus. The tooltip sits on <body>,
   so neither the list's scroll area nor the panel's edge can cut it. */
import {store} from '../state.js';
import {zoomFactor} from '../shellZoom.js';

export const AUTO_TEXT = 'Added by autoplay';
export const AUTO_TIP_WAIT = 400;
export const sparkle = size => '<svg class="autospark" width="' + size + '" height="' + size + '" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M12 2.5c.5 4.6 2.9 7 7.5 7.5-4.6.5-7 2.9-7.5 7.5-.5-4.6-2.9-7-7.5-7.5 4.6-.5 7-2.9 7.5-7.5zM19 15.5c.2 1.9 1.1 2.8 3 3-1.9.2-2.8 1.1-3 3-.2-1.9-1.1-2.8-3-3 1.9-.2 2.8-1.1 3-3z"/></svg>';

export function initAutoTip(doc = document) {
 let row = null, pressed = null, tip = null, timer = 0, watch = null;
 const rowOf = t => t && typeof t.closest === 'function' ? t.closest('.uprow.autoplay') : null;
 const hide = () => {
  clearTimeout(timer);
  if (watch) watch.disconnect();
  if (tip) tip.remove();
  row = tip = watch = null;
 };
 const show = () => {
  const text = row.isConnected && !row.closest('.drag-on') ? row.querySelector('.tx') : null;
  if (!text) { hide(); return; }
  tip = doc.createElement('div');
  tip.className = 'autotip';
  tip.setAttribute('role', 'tooltip');
  tip.innerHTML = sparkle(11) + AUTO_TEXT;
  doc.body.appendChild(tip);
  // Rects and the window are visual pixels under the Appearance zoom; left and top are CSS pixels.
  const z = zoomFactor(store.settings.zoom) || 1;
  const box = row.getBoundingClientRect(), list = row.closest('.uplist');
  let top = box.top / z - 2 - tip.offsetHeight;
  // No room above inside the list (its first row): below the row instead of over the Up next heading.
  if (list && top < list.getBoundingClientRect().top / z) top = box.bottom / z + 2;
  tip.style.left = Math.max(8, Math.min(text.getBoundingClientRect().left / z, innerWidth / z - tip.offsetWidth - 8)) + 'px';
  tip.style.top = top + 'px';
  // A redraw of the queue replaces the row under the tooltip.
  watch = new MutationObserver(() => { if (!row.isConnected) hide(); });
  watch.observe(doc.body, {childList: true, subtree: true});
 };
 const arm = next => {
  if (!next || next === row || next === pressed) return;
  hide();
  row = next;
  timer = setTimeout(show, AUTO_TIP_WAIT);
 };
 doc.addEventListener('pointerover', e => { if (e.pointerType !== 'touch') arm(rowOf(e.target)); });
 doc.addEventListener('pointerout', e => {
  const from = rowOf(e.target);
  if (!from || rowOf(e.relatedTarget) === from) return;
  if (from === pressed) pressed = null;
  if (from === row) hide();
 });
 doc.addEventListener('focusin', e => { if (e.target.matches?.(':focus-visible')) arm(rowOf(e.target)); });
 doc.addEventListener('focusout', e => { if (row && rowOf(e.target) === row && rowOf(e.relatedTarget) !== row) hide(); });
 // A press is a click or the start of a drag: the tooltip stays away until the pointer has left that row.
 doc.addEventListener('pointerdown', e => { pressed = rowOf(e.target); hide(); });
 doc.addEventListener('keydown', e => { if (e.key === 'Escape') hide(); });
 doc.addEventListener('scroll', hide, true);
}
