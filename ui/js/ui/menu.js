import {clamp} from '../logic/util.js';
import {motionReduced} from '../motion.js';
import {zoomFactor} from '../shellZoom.js';
import {store} from '../state.js';
import {$, esc} from './dom.js';
import {icon} from './icons.js';

/* ---------- Menus ---------- */
/* The sidebar's sort menu grows from its button (menuIn, 140 ms) and shrinks back (menuOut, 100 ms, the exit easing) before it
   is hidden; every other menu appears and goes at once as before. */
export const MENU_CLOSE_MS = 100;
let closeTimer = 0;
function finishClose() {
 clearTimeout(closeTimer); closeTimer = 0;
 const m = $('#menu');
 if (m.classList) m.classList.remove('closing');
 m.hidden = true;
}
export let menuOpener = null;
export let menuReturn = null;
/* A modal dialog sits in the top layer above everything else on the page and makes the rest inert, so a menu opened over one
   (the More menu of an add-on row in Settings) has to be inside it. It moves in while a dialog is open, and back to where it
   was written when none is. A dialog that redraws its content takes the menu out first and seats it again after. */
export function seatMenu(m = $('#menu')) {
 if (!m || typeof document === 'undefined' || typeof document.querySelector !== 'function') return;
 if (!m._home) m._home = m.parentNode;
 const modal = document.querySelector('dialog[open]');
 const want = modal || m._home;
 if (want && m.parentNode !== want && typeof want.appendChild === 'function') want.appendChild(m);
}
export function openMenu(btn, items, opts = {}) {
 closeMenu();
 if (closeTimer) finishClose();
 const m = $('#menu');
 seatMenu(m);
 if (m.classList) m.classList.remove('closing');
 const parts = [opts.title ? '<div class="mh" id="menuTitle">' + esc(opts.title) + '</div>' : ''];
 let openGroup = null;
 for (const it of items) {
  const group = it !== '-' ? it.group || null : null;
  if (group !== openGroup) {
   if (openGroup) parts.push('</div>');
   if (group) parts.push('<div role="group" aria-labelledby="menu-g-' + esc(group) + '">');
   openGroup = group;
  }
  if (it === '-') { parts.push('<div class="sep" role="separator"></div>'); continue; }
  if (it.heading) { parts.push('<div class="mh mh-sub"' + (group ? ' id="menu-g-' + esc(group) + '"' : '') + '>' + esc(it.heading) + '</div>'); continue; }
  const checked = it.checked !== undefined;
  const role = it.checkbox ? 'menuitemcheckbox' : checked ? 'menuitemradio' : 'menuitem';
  const mark = it.icon !== undefined || it.blankIcon ? '<span class="mi-ic">' + (it.icon || '') + '</span>' : '';
  parts.push('<button role="' + role + '"' + (checked ? ' aria-checked="' + it.checked + '"' : '') + (it.disabled ? ' aria-disabled="true"' : '') + ' tabindex="-1" data-mi="' + esc(it.id) + '">' + mark + '<span class="mi-t">' + esc(it.label) + '</span>' + (checked ? icon('check', 2.2).replace('<svg', '<svg class="tick"') : '') + '</button>');
 }
 if (openGroup) parts.push('</div>');
 m.innerHTML = parts.join('');
 if (opts.title) m.setAttribute('aria-labelledby', 'menuTitle'); else m.removeAttribute('aria-labelledby');
 m.hidden = false; m._items = items; m._onPick = opts.onPick;
 // Under CSS zoom, pointer events, getBoundingClientRect and innerWidth/innerHeight are visual pixels, while
 // offsetWidth/offsetHeight and the left/top we set are logical CSS pixels. Convert the anchor or pointer to the
 // same logical box as the menu's size and the logical viewport before clamping and writing left/top.
 const z = zoomFactor(store.settings.zoom) || 1;
 // `anchor` places the menu under another element than its opener (the search field for its source pill).
 const raw = opts.at ? {left: opts.at.x, right: opts.at.x, top: opts.at.y, bottom: opts.at.y} : (opts.anchor || btn).getBoundingClientRect();
 const r = {left: raw.left / z, right: raw.right / z, top: raw.top / z, bottom: raw.bottom / z};
 const vw = innerWidth / z, vh = innerHeight / z;
 // The sidebar's sort and filter menu sits under the Playlists header flush with the window's left edge; its width and item size
 // are in playlists.css (reference 18).
 if (opts.align === 'side') m.dataset.kind = 'side'; else if (opts.kind) m.dataset.kind = opts.kind; else delete m.dataset.kind;
 m.style.maxHeight = '';
 const mw = m.offsetWidth, mh = m.offsetHeight;
 const gapBelow = opts.align === 'side' || opts.anchor ? 7 : 6;
 const gapAbove = 6;
 let x = opts.align === 'right' ? r.right - mw : r.left, y = (opts.at ? r.top : r.bottom + gapBelow);
 if (opts.align === 'side') x = 0; else x = clamp(x, 8, vw - mw - 8);
 if (opts.at) {
  if (y + mh > vh - 8) y = Math.max(8, r.top - mh);
 } else if (y + mh > vh - 8) {
  // Keep a button-anchored menu clear of its opener: prefer the roomier side and cap height so it scrolls instead of covering the button.
  const spaceBelow = Math.max(0, (vh - 8) - (r.bottom + gapBelow));
  const spaceAbove = Math.max(0, (r.top - gapAbove) - 8);
  if (spaceAbove > spaceBelow) {
   if (mh > spaceAbove) m.style.maxHeight = spaceAbove + 'px';
   y = Math.max(8, r.top - gapAbove - Math.min(mh, spaceAbove));
  } else {
   if (mh > spaceBelow) m.style.maxHeight = spaceBelow + 'px';
   y = r.bottom + gapBelow;
  }
 }
 // The sidebar menu grows from its button: the transform origin sits on the edge nearest the button's centre.
 m.style.transformOrigin = opts.align === 'side' && btn ? ((r.left + r.right) / 2 - x) + 'px ' + (y < r.top ? '100%' : '0px') : '';
 m.style.left = x + 'px'; m.style.top = y + 'px';
 menuOpener = btn; if (btn) btn.setAttribute('aria-expanded', 'true');
 menuReturn = opts.returnTo || btn || null;
 const first = m.querySelector('[aria-checked="true"]') || m.querySelector('[data-mi]'); if (first) first.focus();
}
/* Closes the menu. `refocus` puts focus back on the opener, or on the row/card a context menu was opened on. */
export function closeMenu(refocus) {
 const m = $('#menu'); if (m.hidden) return;
 if (m.classList && m.classList.contains('closing')) return;
 if (m.dataset.kind === 'side' && !motionReduced() && typeof setTimeout === 'function' && m.classList) { m.classList.add('closing'); closeTimer = setTimeout(finishClose, MENU_CLOSE_MS); }
 else m.hidden = true;
 const opener = menuOpener, back = menuReturn || opener;
 if (opener) opener.setAttribute('aria-expanded', 'false');
 menuOpener = null; menuReturn = null;
 if (!refocus || !back || typeof back.focus !== 'function') return;
 if (document.body && typeof document.body.contains === 'function' && !document.body.contains(back)) return;
 back.focus();
}
