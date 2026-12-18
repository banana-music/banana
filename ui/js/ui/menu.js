import {clamp} from '../logic/util.js';
import {zoomFactor} from '../shellZoom.js';
import {store} from '../state.js';
import {$, esc} from './dom.js';
import {icon} from './icons.js';

/* ---------- Menus ---------- */
export let menuOpener = null;
export let menuReturn = null;
export function openMenu(btn, items, opts = {}) {
 closeMenu();
 const m = $('#menu');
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
  parts.push('<button role="' + role + '"' + (checked ? ' aria-checked="' + it.checked + '"' : '') + ' tabindex="-1" data-mi="' + esc(it.id) + '">' + mark + '<span class="mi-t">' + esc(it.label) + '</span>' + (checked ? icon('check', 2.2).replace('<svg', '<svg class="tick"') : '') + '</button>');
 }
 if (openGroup) parts.push('</div>');
 m.innerHTML = parts.join('');
 if (opts.title) m.setAttribute('aria-labelledby', 'menuTitle'); else m.removeAttribute('aria-labelledby');
 m.hidden = false; m._items = items; m._onPick = opts.onPick;
 // Under CSS zoom, pointer events, getBoundingClientRect and innerWidth/innerHeight are visual pixels, while
 // offsetWidth/offsetHeight and the left/top we set are logical CSS pixels. Convert the anchor or pointer to the
 // same logical box as the menu's size and the logical viewport before clamping and writing left/top.
 const z = zoomFactor(store.settings.zoom) || 1;
 const raw = opts.at ? {left: opts.at.x, right: opts.at.x, top: opts.at.y, bottom: opts.at.y} : btn.getBoundingClientRect();
 const r = {left: raw.left / z, right: raw.right / z, top: raw.top / z, bottom: raw.bottom / z};
 const vw = innerWidth / z, vh = innerHeight / z;
 // The sidebar's sort and filter menu sits under the Playlists header flush with the window's left edge; its width and item size
 // are in components.css (reference 18).
 if (opts.align === 'side') m.dataset.kind = 'side'; else delete m.dataset.kind;
 const mw = m.offsetWidth, mh = m.offsetHeight;
 let x = opts.align === 'right' ? r.right - mw : r.left, y = (opts.at ? r.top : r.bottom + 6);
 if (opts.align === 'side') { x = 0; y = r.bottom + 7; } else x = clamp(x, 8, vw - mw - 8);
 if (y + mh > vh - 8) y = Math.max(8, (opts.at ? r.top : r.top - 6) - mh);
 m.style.left = x + 'px'; m.style.top = y + 'px';
 menuOpener = btn; if (btn) btn.setAttribute('aria-expanded', 'true');
 menuReturn = opts.returnTo || btn || null;
 const first = m.querySelector('[aria-checked="true"]') || m.querySelector('[data-mi]'); if (first) first.focus();
}
/* Closes the menu. `refocus` puts focus back on the opener, or on the row/card a context menu was opened on. */
export function closeMenu(refocus) {
 const m = $('#menu'); if (m.hidden) return;
 m.hidden = true;
 const opener = menuOpener, back = menuReturn || opener;
 if (opener) opener.setAttribute('aria-expanded', 'false');
 menuOpener = null; menuReturn = null;
 if (!refocus || !back || typeof back.focus !== 'function') return;
 if (document.body && typeof document.body.contains === 'function' && !document.body.contains(back)) return;
 back.focus();
}
