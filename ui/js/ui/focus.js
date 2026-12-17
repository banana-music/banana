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

/* Gives focus back to the control the key names, without scrolling. False when it is gone. */
export function restoreFocus(root, key) {
 if (!root || !key) return false;
 const el = root.querySelector(key);
 if (!el || typeof el.focus !== 'function') return false;
 el.focus({preventScroll: true});
 return true;
}
