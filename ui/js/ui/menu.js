import {clamp} from '../logic/util.js';
import {$, esc} from './dom.js';
import {icon} from './icons.js';

/* ---------- Menus ---------- */
export let menuOpener = null;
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
 const r = opts.at ? {left: opts.at.x, bottom: opts.at.y, right: opts.at.x, top: opts.at.y} : btn.getBoundingClientRect();
 // The sidebar's sort and filter menu sits under the Playlists header at the rows' width, with its own item size (18).
 if (opts.align === 'side') m.dataset.kind = 'side'; else delete m.dataset.kind;
 const mw = m.offsetWidth, mh = m.offsetHeight;
 let x = opts.align === 'right' ? r.right - mw : r.left, y = (opts.at ? r.top : r.bottom + 6);
 if (opts.align === 'side') { x = 16; y = r.bottom + 8; m.style.width = (240 - 32) + 'px'; } else m.style.width = '';
 x = clamp(x, 8, innerWidth - mw - 8); if (y + mh > innerHeight - 8) y = Math.max(8, (opts.at ? r.top : r.top - 6) - mh);
 m.style.left = x + 'px'; m.style.top = y + 'px';
 menuOpener = btn; if (btn) btn.setAttribute('aria-expanded', 'true');
 const first = m.querySelector('[aria-checked="true"]') || m.querySelector('[data-mi]'); if (first) first.focus();
}
export function closeMenu(refocus) { const m = $('#menu'); if (m.hidden) return; m.hidden = true; if (menuOpener) { menuOpener.setAttribute('aria-expanded', 'false'); if (refocus) menuOpener.focus(); } menuOpener = null; }
