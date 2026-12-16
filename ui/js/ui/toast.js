import {$, esc} from './dom.js';

/* ---------- Toast ---------- */
export let toastTimer = 0;
export function toast(text, undo) {
 const t = $('#toast'); clearTimeout(toastTimer);
 t.innerHTML = '<span>' + esc(text) + '</span>' + (undo ? '<button data-act="toastUndo">Undo</button>' : '');
 t._undo = undo; t.hidden = false;
 toastTimer = setTimeout(() => { t.hidden = true; }, undo ? 7000 : 4000);
}
