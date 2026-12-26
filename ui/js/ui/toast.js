import {$, $$, esc} from './dom.js';

/* ---------- Toast ---------- */
export let toastTimer = 0;
/* A modal dialog covers the whole page and blocks clicks outside it, so the one toast moves into the dialog on top and
   back out when that closes. It is held here because a dialog that redraws itself takes the toast out of the page. */
let node = null;
function seat() {
 const open = [...$$('dialog[open]')];
 const home = open.find(d => d.contains(document.activeElement)) || open[open.length - 1] || document.body;
 if (node && node.parentNode !== home && typeof home.appendChild === 'function') home.appendChild(node);
}
/* Dialogs opening, closing and redrawing all carry a message that is still up along with them. */
export function watchDialogs() {
 if (typeof MutationObserver !== 'function') return;
 const watch = new MutationObserver(() => { if (node && !node.hidden) seat(); });
 for (const d of $$('dialog')) watch.observe(d, {attributes: true, attributeFilter: ['open'], childList: true});
}
let dismissCallback;

function dismiss() {
 const callback = dismissCallback;
 dismissCallback = undefined;
 callback?.();
}

/* `undo` puts a button on the message; `label` names it when it does something else than undo. */
export function toast(text, undo, dismissed, label = 'Undo', ms = undo ? 7000 : 4000) {
 clearTimeout(toastTimer);
 dismiss();
 node = node || $('#toast');
 const dialog = $('#songInfo');
 // Song info has a status line of its own for plain messages. One with Undo uses the toast, so the button can be pressed.
 const inline = !undo && dialog && dialog.open ? $('#songInfoStatus') : null;
 const t = inline || node;
 if (inline) node.hidden = true; else seat();
 t.innerHTML = '<span>' + esc(text) + '</span>' + (undo ? '<button data-act="toastUndo">' + esc(label) + '</button>' : '');
 dismissCallback = dismissed;
 t._undo = undo ? () => {
  t._undo = undefined;
  dismissCallback = undefined;
  undo();
 } : undefined;
 t.hidden = false;
 const close = () => {
  t.hidden = true;
  t._undo = undefined;
  dismiss();
 };
 const timer = toastTimer = setTimeout(close, ms);
 // A loading message can end early without closing a newer toast.
 return () => {
  if (toastTimer !== timer) return;
  clearTimeout(timer);
  close();
 };
}
