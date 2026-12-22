import {$, esc} from './dom.js';

/* ---------- Toast ---------- */
export let toastTimer = 0;
/* `undo` puts a button on the message; `label` names it when it does something else than undo. */
export function toast(text, undo, label = 'Undo') {
 clearTimeout(toastTimer);
 const global = $('#toast');
 const dialog = $('#songInfo');
 // A modal dialog's backdrop and top layer cover the page toast, so confirmations from Song info show inside the dialog.
 const inline = dialog && dialog.open ? $('#songInfoStatus') : null;
 const t = inline || global;
 if (inline) global.hidden = true;
 t.innerHTML = '<span>' + esc(text) + '</span>' + (undo && !inline ? '<button data-act="toastUndo">' + esc(label) + '</button>' : '');
 t._undo = undo; t.hidden = false;
 toastTimer = setTimeout(() => { t.hidden = true; }, undo ? 7000 : 4000);
}
