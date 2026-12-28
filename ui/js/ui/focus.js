/* ---------- Keeping keyboard focus across a redraw ----------
   A page that is drawn again (a cover arrived, the window changed size) replaces its buttons. The control that had focus is
   found again by what it says it is, so Tab and Enter carry on where they were. */
const ATTRS = ['data-act', 'data-id', 'data-ctx', 'data-route', 'data-song', 'aria-label'];

/* A selector for the control that has focus inside `root`, or null when focus is elsewhere or the control says nothing. */
export function focusKey(root, el) {
 if (!root || !el || el === root || typeof el.getAttribute !== 'function' || !root.contains(el)) return null;
 let key = '';
 for (const a of ATTRS) { const v = el.getAttribute(a); if (v !== null) key += '[' + a + '="' + CSS.escape(v) + '"]'; }
 return key ? String(el.tagName || '').toLowerCase() + key : null;
}

// Only controls with text offsets support restoring a value and selection.
export function textSelection(el) {
 if (typeof el?.value !== 'string' || typeof el.selectionStart !== 'number' || typeof el.selectionEnd !== 'number') return null;
 return {value: el.value, start: el.selectionStart, end: el.selectionEnd, direction: el.selectionDirection};
}

/* Runs a redraw that replaces buttons inside `root` and puts keyboard focus back on the same control. A control whose label
   or target changed with the song (the heart, the artist link) is found by what it does; one that is gone hands focus to
   `fallback`, so it never drops to the top of the page. */
const ACTION_ATTRS = ['data-act', 'data-route', 'data-ctl'];
export function keepFocus(root, draw, fallback) {
 const had = typeof document !== 'undefined' ? document.activeElement : null;
 const key = had && typeof root?.contains === 'function' ? focusKey(root, had) : null;
 let loose = '';
 if (key) for (const a of ACTION_ATTRS) { const v = had.getAttribute(a); if (v !== null) loose += '[' + a + '="' + CSS.escape(v) + '"]'; }
 if (loose) loose = had.tagName.toLowerCase() + loose;
 draw();
 if (!key) return;
 const now = document.activeElement;
 // The control is still there, or the redraw moved focus somewhere on purpose.
 if (now && now !== document.body && (now !== had || had.isConnected !== false)) return;
 for (const selector of [key, loose, fallback]) {
  // The fallback may sit outside the part that was drawn again, like the Now playing panel's arrow.
  const el = selector ? root.querySelector(selector) || (selector === fallback ? document.querySelector(selector) : null) : null;
  if (el && !el.disabled && typeof el.focus === 'function') { el.focus({preventScroll: true}); return; }
 }
}

/* Gives focus back to the control the key names, without scrolling. False when it is gone. */
export function restoreFocus(root, key, text) {
 if (!key || typeof root?.querySelector !== 'function') return false;
 const el = root.querySelector(key);
 if (!el || typeof el.focus !== 'function') return false;
 el.focus({preventScroll: true});
 if (text && textSelection(el)) {
  if (el.value !== text.value) el.value = text.value;
  el.setSelectionRange(text.start, text.end, text.direction);
 }
 return true;
}
