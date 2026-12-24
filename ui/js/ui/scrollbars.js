/* Scrollbar visibility for Up next, the playlist genre picker and the player column of Full screen. Chromium paints the ::-webkit-scrollbar-thumb but does not repaint it when only
   :hover or :focus-within on the list changes, so the list also carries .scroll-on: while the pointer is over it,
   while focus is inside it, and while a pointer is held down in it (dragging the thumb). player.css reads the class
   beside the pseudo-classes, and the scrollbar gutter stays reserved at all times. */

export function initScrollbars(doc = document) {
  let over = null, down = null;
  const listOf = t => t && typeof t.closest === 'function' ? (t.closest('.uplist') ?? t.closest('.plgenreoptions') ?? t.closest('.fs-main')) : null;
  const holds = (list, node) => !!(list && node && typeof list.contains === 'function' && list.contains(node));
  const sync = list => {
    if (!list || !list.classList) return;
    list.classList.toggle('scroll-on', list === over || list === down || holds(list, doc.activeElement));
  };
  doc.addEventListener('pointerover', e => {
    const l = listOf(e.target);
    if (l === over) return;
    const prev = over; over = l;
    sync(prev); sync(l);
  });
  doc.addEventListener('pointerout', e => {
    const l = listOf(e.target);
    if (!l || l !== over) return;
    // Moving between children of the same list is not leaving it.
    if (listOf(e.relatedTarget) === l) return;
    over = null; sync(l);
  });
  doc.addEventListener('pointerdown', e => {
    const l = listOf(e.target);
    if (!l || !e.target) return;
    down = l; sync(l);
  });
  const release = () => { const l = down; if (!l) return; down = null; sync(l); };
  doc.addEventListener('pointerup', release, true);
  doc.addEventListener('pointercancel', release, true);
  doc.addEventListener('focusin', e => sync(listOf(e.target)));
  doc.addEventListener('focusout', e => {
    const l = listOf(e.target);
    if (l) queueMicrotask(() => sync(l));
  });
  const win = doc.defaultView;
  if (win && typeof win.addEventListener === 'function') win.addEventListener('blur', release);
}
