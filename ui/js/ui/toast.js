import {$, esc} from './dom.js';

/* ---------- Toast ---------- */
export let toastTimer = 0;
let dismissCallback;

function dismiss() {
 const callback = dismissCallback;
 dismissCallback = undefined;
 callback?.();
}

/* `undo` puts a button on the message; `label` names it when it does something else than undo. */
export function toast(text, undo, dismissed, label = 'Undo') {
 clearTimeout(toastTimer);
 dismiss();
 const global = $('#toast');
 const dialog = $('#songInfo');
 // A modal dialog's backdrop and top layer cover the page toast, so confirmations from Song info show inside the dialog.
 const inline = dialog && dialog.open ? $('#songInfoStatus') : null;
 const t = inline || global;
 if (inline) global.hidden = true;
 t.innerHTML = '<span>' + esc(text) + '</span>' + (undo && !inline ? '<button data-act="toastUndo">' + esc(label) + '</button>' : '');
 dismissCallback = dismissed;
 t._undo = undo && !inline ? () => {
  t._undo = undefined;
  dismissCallback = undefined;
  undo();
 } : undefined;
 t.hidden = false;
 toastTimer = setTimeout(() => {
  t.hidden = true;
  t._undo = undefined;
  dismiss();
 }, undo ? 7000 : 4000);
}
