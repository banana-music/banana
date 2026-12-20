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
