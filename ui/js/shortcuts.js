/* Keyboard shortcuts: the single catalog used by Settings and the shortcut sheet, a pure key resolver and
   the sheet dialog controller. Shortcuts only run outside text fields, menus, tabs and dialogs; main.js wires
   the resolved action to the app actions. No shortcut depends on a provider, so this module stays UI-only. */
import {$} from './ui/dom.js';
import {icon} from './ui/icons.js';

export const LIST_PAGE = 6;
export const LIST_KEYS = ['ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown'];
const MAC_RE = /mac|iphone|ipad|ipod/i;

/* Platform labels: macOS shows Command, Option and Shift symbols; Windows and Linux spell Ctrl, Alt and Shift.
   The spoken label is for the key group's aria-label, where a lone symbol can read poorly. */
export function isMacPlatform(nav) {
 const n = nav === undefined ? (typeof navigator !== 'undefined' ? navigator : null) : nav;
 if (!n) return false;
 const p = (n.userAgentData && n.userAgentData.platform) || n.platform || n.userAgent || '';
 return MAC_RE.test(String(p));
}
/* What a sentence calls the computer: "on this Mac" there, "on this PC" anywhere else. */
export const pcOrMac = () => isMacPlatform() ? 'Mac' : 'PC';
/* The key that selects a song. macOS takes Ctrl+Space for the keyboard language and Cmd+Space for Spotlight. */
export const selectKey = (mac = isMacPlatform()) => (mac ? 'Shift' : 'Ctrl') + '+Space';

const TOKENS = {
 Mod: (mac, spoken) => mac ? (spoken ? 'Command' : '⌘') : (spoken ? 'Ctrl' : 'Ctrl'),
 Alt: (mac, spoken) => mac ? (spoken ? 'Option' : '⌥') : (spoken ? 'Alt' : 'Alt'),
 Shift: (mac, spoken) => mac ? (spoken ? 'Shift' : '⇧') : 'Shift',
 Ctrl: (mac, spoken) => mac ? (spoken ? 'Control' : '⌃') : 'Ctrl',
 Enter: mac => mac ? 'Return' : 'Enter',
 Space: () => 'Space',
 Esc: () => 'Esc',
 Menu: () => 'Menu',
 PgUp: () => 'Page Up',
 PgDn: () => 'Page Down'
};
const labelOf = (token, mac, spoken = false) => TOKENS[token] ? TOKENS[token](mac, spoken) : token;

const CATALOG = [
 {title: 'Playback', items: [
  {id: 'play', label: 'Play or pause', keys: [['Space']]},
  {id: 'next', label: 'Next song', keys: [['Mod', '→']]},
  {id: 'prev', label: 'Previous song', keys: [['Mod', '←']]},
  {id: 'mute', label: 'Mute or unmute', keys: [['M']]},
  {id: 'shuffle', label: 'Turn shuffle on or off', keys: [['Mod', 'S']]},
  {id: 'repeat', label: 'Cycle repeat', keys: [['Mod', 'R']]},
  {id: 'like', label: 'Like or unlike the current song', keys: [['L']]},
  {id: 'lyricsTiming', label: 'Show synced lyrics earlier or later', keys: [['['], [']']], desc: 'While lyrics have focus.'}
 ]},
 {title: 'Search and lists', items: [
  {id: 'search', label: 'Go to search', keys: [['Mod', 'K'], ['/']]},
  {id: 'find', label: 'Search, or find playlists from the sidebar', keys: [['Mod', 'F']]},
  {id: 'searchFilter', label: 'Filter a search by artist:, album: or year:', keys: [[':']]},
  {id: 'listMove', label: 'Move between list rows', keys: [['↑'], ['↓']]},
  {id: 'listEnds', label: 'First or last row in a list', keys: [['Home'], ['End']]},
  {id: 'listPage', label: 'Page up or down a long list', keys: [['PgUp'], ['PgDn']]}
 ]},
 {title: 'Songs and selection', items: [
  {id: 'select', label: 'Select or deselect a song', keys: [['Mod', 'Click']]},
  {id: 'selectRange', label: 'Select a range of songs', keys: [['Shift', 'Click']]},
  {id: 'selectAll', label: 'Select all songs in the list or Up next', keys: [['Mod', 'A']], desc: mac => selectKey(mac) + ' toggles a song. Shift+Up or Shift+Down selects a range.'},
  {id: 'clearSelection', label: 'Clear the selection', keys: [['Esc']]},
  {id: 'placeSongs', label: 'Choose a playlist or a position in Up next', keys: [['Mod', 'Shift', 'Enter']], desc: 'On a song, selection, album or playlist card.'},
  {id: 'reorder', label: 'Move a song in Up next, a playlist or the sidebar, or a row while you edit Home', keys: [['Alt', '↑'], ['Alt', '↓']]}
 ]},
 {title: 'Interface', items: [
  {id: 'panel', label: 'Show or hide the Now playing panel', keys: [['Alt', 'Shift', 'R']]},
  {id: 'fullscreen', label: 'Show or leave full screen Now playing', keys: [['F']], desc: 'Esc also leaves it.'},
  {id: 'queue', label: 'Focus the Up next queue', keys: [['Alt', 'Shift', 'Q']]},
  {id: 'settings', label: 'Open or close Settings', keys: [['Mod', ',']]},
  {id: 'help', label: 'Open keyboard shortcuts', keys: [['?']]},
  {id: 'escape', label: 'Close a menu, dialog or search', keys: [['Esc']]},
  {id: 'back', label: 'Go back', keys: [['Alt', '←']]},
  {id: 'fwd', label: 'Go forward', keys: [['Alt', '→']]},
  {id: 'context', label: 'Open the menu for the focused song or playlist', keys: mac => mac ? [['Ctrl', 'Enter']] : [['Menu'], ['Shift', 'F10']]}
 ]}
];

function localizeKeys(alts, mac) {
 return alts.map(combo => ({
  display: combo.map(token => labelOf(token, mac, false)),
  spoken: combo.map(token => labelOf(token, mac, true))
 }));
}
export function shortcutGroups(mac = isMacPlatform()) {
 return CATALOG.map(group => ({
  title: group.title,
  items: group.items.map(it => ({
   id: it.id,
   label: it.label,
   desc: typeof it.desc === 'function' ? it.desc(!!mac) : it.desc || '',
   keys: localizeKeys(typeof it.keys === 'function' ? it.keys(!!mac) : it.keys, !!mac)
  }))
 }));
}
/* Keycaps for one shortcut. Alternatives are separate key groups joined by a small "or" that is hidden from
   screen readers; each chord carries its own spoken aria-label ("Command plus K"). */
export function keysHtml(alts) {
 const combos = (alts || []).map(combo => {
  if (combo && !Array.isArray(combo) && Array.isArray(combo.display)) return {display: combo.display.map(String), spoken: (Array.isArray(combo.spoken) ? combo.spoken : combo.display).map(String)};
  if (combo && !Array.isArray(combo) && combo.display !== undefined) return {display: [String(combo.display)], spoken: [String(combo.spoken !== undefined ? combo.spoken : combo.display)]};
  const keys = Array.isArray(combo) ? combo : [combo];
  const norm = keys.map(k => k && typeof k === 'object' ? {display: String(k.display !== undefined ? k.display : k.spoken ?? ''), spoken: String(k.spoken !== undefined ? k.spoken : k.display ?? '')} : {display: String(k ?? ''), spoken: String(k ?? '')});
  return {display: norm.map(k => k.display), spoken: norm.map(k => k.spoken)};
 });
 if (!combos.length) return '';
 const esc = s => String(s).replace(/[&<>"]/g, ch => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[ch]));
 const comboHtml = c => '<span class="keys" aria-label="' + esc(c.spoken.join(' plus ')) + '">' + c.display.map(k => '<kbd class="kbd">' + esc(k) + '</kbd>').join('') + '</span>';
 if (combos.length === 1) return comboHtml(combos[0]);
 return '<span class="keyalts" role="group" aria-label="' + esc(combos.map(c => c.spoken.join(' plus ')).join(' or ')) + '">' + combos.map(comboHtml).join('<span class="keyor" aria-hidden="true">or</span>') + '</span>';
}
export function shortcutSheetHtml(mac = isMacPlatform()) {
 const groups = shortcutGroups(mac).map(group => '<section class="sgroup sheetgroup" aria-label="' + group.title + '" data-shortcut-group="' + group.title + '"><h3>' + group.title + '</h3><div class="scard">' +
  group.items.map(it => '<div class="srow sheetrow" data-shortcut="' + it.id + '"><div class="l"><div class="lt">' + it.label + '</div>' + (it.desc ? '<div class="ld">' + it.desc + '</div>' : '') + '</div>' + keysHtml(it.keys) + '</div>').join('') +
  '</div></section>').join('');
 return '<div class="sheetwin" role="document"><div class="shead"><h2 id="shortcutTitle">Keyboard shortcuts</h2><button class="circle sheetclose" data-act="closeShortcuts" aria-label="Close keyboard shortcuts">' + icon('x', 2) + '</button></div><div class="sheetbody" tabindex="0">' + groups + '</div></div>';
}

/* ---------- Target classification and key resolution (pure, so tests cover every chord) ---------- */
const EDIT_SEL = 'input, textarea, select, [contenteditable="true"], [contenteditable="plaintext-only"], [contenteditable=""]';
const PLAY_CONTROL_SEL = 'button,[role=switch],[role=radio],[role=tab],[role=slider],a,input,tr';
const ARROW_JOB_SEL = '.tt tbody tr, .uprow, #seek, #vol, [role="slider"], [role="tablist"], [role="tab"], [role="radiogroup"], [role="radio"], [role="menu"], [role="menuitem"], .rz-handle, dialog, #menu';
export function isTypingTarget(t) {
 if (!t) return false;
 if (t.isContentEditable) return true;
 const tag = t.tagName ? String(t.tagName).toUpperCase() : '';
 if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
 return typeof t.closest === 'function' && !!t.closest(EDIT_SEL);
}
export function shortcutContext(t, flags = {}) {
 const closest = t && typeof t.closest === 'function' ? sel => t.closest(sel) : () => null;
 return {
  editing: isTypingTarget(t),
  menuOpen: !!flags.menuOpen,
  dialogOpen: !!flags.dialogOpen,
  inTab: !!closest('[role="tablist"], [role="tab"]'),
  inArrowList: !!closest(ARROW_JOB_SEL),
  onControl: !!closest(PLAY_CONTROL_SEL)
 };
}
/* One pure place decides what a key press means. Button-like controls keep Space for themselves, lists, tabs
   and sliders keep the arrow keys, and nothing fires while typing, in a menu, in a tab or in a dialog. */
export function resolveShortcut(e, ctx = {}) {
 if (!e || e.defaultPrevented || e.isComposing || e.repeat) return null;
 if (ctx.editing || ctx.menuOpen || ctx.dialogOpen || ctx.inTab) return null;
 const key = typeof e.key === 'string' ? e.key : '';
 const low = key.toLowerCase();
 const code = typeof e.code === 'string' ? e.code : '';
 const mod = !!(e.ctrlKey || e.metaKey), alt = !!e.altKey, shift = !!e.shiftKey;
 const letter = (l, useCode) => low === l || (useCode && code === 'Key' + l.toUpperCase());
 // With both it is a key of the menus: Control+Command+F is the full screen of macOS.
 if (e.ctrlKey && e.metaKey && isMacPlatform()) return null;
 if (alt && !mod) {
  if (key === 'ArrowLeft') return 'back';
  if (key === 'ArrowRight') return 'fwd';
  if (shift && letter('r', true)) return 'togglePanel';
  if (shift && letter('q', true)) return 'focusQueue';
  return null;
 }
 if (mod && !alt) {
  if (!shift && low === 'k') return 'search';
  if (!shift && low === 'f') return 'find';
  if (!shift && letter('s', true)) return 'shuffle';
  if (!shift && letter('r', true)) return 'repeat';
  if (key === 'ArrowRight') return 'next';
  if (key === 'ArrowLeft') return 'prev';
  if (key === '?' || (shift && (code === 'Slash' || low === '/'))) return 'help';
  return null;
 }
 if (alt) return null;
 if (key === '?') return 'help';
 if (key === ' ') return ctx.onControl ? null : 'playPause';
 if (low === '/') return 'search';
 if (low === 'm') return 'mute';
 if (low === 'l') return 'like';
 if (low === 'f') return 'fullscreen';
 return null;
}
/* Index after Home, End, Page Up/Down or an arrow in a focused list; -1 when the key is not a list key. */
export function listTargetIndex(index, count, key, page = LIST_PAGE) {
 if (!Number.isInteger(index) || index < 0 || !Number.isInteger(count) || count <= 0 || index >= count) return -1;
 const last = count - 1;
 const step = Number.isInteger(page) && page > 0 ? page : LIST_PAGE;
 if (key === 'Home') return 0;
 if (key === 'End') return last;
 if (key === 'PageUp') return Math.max(0, index - step);
 if (key === 'PageDown') return Math.min(last, index + step);
 if (key === 'ArrowUp') return Math.max(0, index - 1);
 if (key === 'ArrowDown') return Math.min(last, index + 1);
 return -1;
}

/* ---------- Shortcut sheet dialog ---------- */
let sheetOpener = null;
export function openShortcutSheet() {
 const d = $('#shortcuts');
 if (!d || d.open) return false;
 sheetOpener = document.activeElement || null;
 d.innerHTML = shortcutSheetHtml();
 d.showModal();
 const body = d.querySelector ? d.querySelector('.sheetbody') : null;
 if (body && typeof body.focus === 'function') body.focus();
 return true;
}
export function closeShortcutSheet() {
 const d = $('#shortcuts');
 if (d && d.open) d.close();
}
export function bindShortcutSheet() {
 const d = $('#shortcuts');
 if (!d || typeof d.addEventListener !== 'function') return;
 d.addEventListener('cancel', e => { e.preventDefault(); closeShortcutSheet(); });
 d.addEventListener('close', () => {
  if (sheetOpener && document.body && typeof document.body.contains === 'function' && document.body.contains(sheetOpener) && typeof sheetOpener.focus === 'function') sheetOpener.focus();
  sheetOpener = null;
 });
 d.addEventListener('click', e => {
  if (e.target !== d || !d.firstElementChild || typeof d.firstElementChild.getBoundingClientRect !== 'function') return;
  const r = d.firstElementChild.getBoundingClientRect(), x = e.clientX, y = e.clientY;
  if (x < r.left || x > r.right || y < r.top || y > r.bottom) closeShortcutSheet();
 });
}
