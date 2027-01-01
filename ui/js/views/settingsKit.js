/* The parts every Settings row is built from (docs/settings-rules.md, the settings-0.2.2 handoff): a row with its icon, name
   and marks, a switch, a segmented choice, a dropdown that opens Banana's own menu, a slider, a round button, a button that
   asks once before it signs out, disconnects, clears or removes, a list that opens, and the tooltip that names every icon.
   Everything is drawn as HTML for the Settings window, which redraws as a whole; what has to outlive a redraw (an open
   question, an open list, a check that just finished) is kept here. */
import {APPLE_FRUIT, F, OFF_SLASH, P, SERVICE_PATHS, SLASH, bars, icon} from '../ui/icons.js';
import {esc} from '../ui/dom.js';
import {openMenu} from '../ui/menu.js';

/* An outline icon at the size the design gives it (19 in rows and on round buttons, 16 in marks and menus). */
export const ic = (name, size = 19) => P[name] || name === 'timebar' ? icon(name, 1.9).replace('<svg', '<svg width="' + size + '" height="' + size + '"') : F[name] ? svg(F[name], size, true) : '';
const svg = (inner, size, fill) => '<svg width="' + size + '" height="' + size + '" viewBox="0 0 24 24" ' + (fill ? 'fill="currentColor"' : 'fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"') + ' aria-hidden="true">' + inner + '</svg>';
/* A service's own logo, filled. `apple` is the Apple fruit (marks); `appleMusic` the Apple Music tile (row icons). */
export function logo(id, size = 19, slash = false) {
 const path = id === 'apple' ? APPLE_FRUIT : SERVICE_PATHS[id === 'appleMusic' ? 'apple' : id];
 return path ? svg(path + (slash ? SLASH : ''), size, true) : '';
}
/* An outline icon with a slash through it: set up and off. */
export const offIcon = (name, size = 19) => svg(P[name] + OFF_SLASH, size);
export const barsIcon = (q, size = 17) => svg(bars(q), size, true);

/* The yellow check on a tile or button that is set up and on. */
export const BADGE = '<span class="kbdg" aria-hidden="true">' + icon('check', 3).replace('<svg', '<svg width="11" height="11"') + '</span>';

/* ---------- Marks ---------- */
/* A small mark after a row's name. Its words show in the tooltip and are what a screen reader says.
   kind: info, risk, send, folder, ok, or {logo, slash} for "not used for that service", or {logos: [...]} for "only for". */
const MARK_ICON = {info: 'info', risk: 'triangle-alert', send: 'send', folder: 'folder', ok: 'circle-check'};
export function markHtml(m) {
 const kind = m.kind;
 const face = typeof kind === 'string' ? ic(MARK_ICON[kind], 16) : kind.logos ? kind.logos.map(id => logo(id, 16)).join('') : logo(kind.logo, 18, !!kind.slash);
 return '<button type="button" class="kmark' + (kind === 'risk' ? ' w' : '') + (kind.logos ? ' logos' : '') + '" aria-label="' + esc(m.text) + '" data-tip="wide">' + face + '</button>';
}

/* ---------- Rows and cards ---------- */
/* One row: icon, name, marks, space, control. `lead` is an icon name, `leadHtml` anything else (a tile, a logo). The words of
   the marks and of `desc` are joined into the text the control points to with aria-describedby, as the old help lines were. */
export function row({k, lead, leadHtml, name, nameHtml, marks = [], line, lineHtml, control = '', cls = '', tile = false, status = false, attrs = ''}) {
 const shown = marks.filter(Boolean);
 const desc = describedBy(k, shown);
 const second = lineHtml !== undefined ? lineHtml : line ? esc(line) : '';
 const tall = !!second || tile;
 const leadPart = leadHtml !== undefined ? leadHtml : lead ? '<span class="klead">' + ic(lead) + '</span>' : '';
 return '<div class="krow' + (tall ? ' tall' : '') + (tile ? ' tiled' : '') + (cls ? ' ' + cls : '') + '"' + attrs + '>' + leadPart +
  '<span class="ktx"><span class="klb"><span class="kname" id="lbl-' + esc(k) + '">' + (nameHtml !== undefined ? nameHtml : esc(name)) + '</span>' + shown.map(markHtml).join('') + '</span>' +
  (second ? '<span class="ksm"' + (status ? ' role="status"' : '') + '>' + second + '</span>' : '') + '</span>' + desc + endHtml(control) + '</div>';
}
/* The end of a row: the space, then its controls, in one group so that a narrow window can put them all below the name (settings.css). */
export const endHtml = control => control ? '<div class="kctl"><span class="ksp"></span>' + control + '</div>' : '<span class="ksp"></span>';
const describedBy = (k, marks) => marks.length ? '<span class="sr" id="dsc-' + esc(k) + '">' + esc(marks.map(m => m.text).join(' ')) + '</span>' : '';
export const descAttr = (k, marks) => marks && marks.filter(Boolean).length ? ' aria-describedby="dsc-' + esc(k) + '"' : '';
/* A service's or an app's tile. `face` is its logo at 19. Connected: a yellow check; not connected: the logo faint. The tooltip
   says only which of the two it is, a screen reader hears the service too. `plain`: a tile that can't be connected. */
export function tileHtml(name, face, {on = false, plain = false, cls = ''} = {}) {
 const said = plain ? '' : ' role="img" aria-label="' + esc(name + (on ? ', connected' : ', not connected')) + '" data-tip data-say="' + (on ? 'Connected' : 'Not connected') + '"';
 return '<span class="ktile' + (on ? '' : ' no') + (cls ? ' ' + cls : '') + '"' + (said || ' aria-hidden="true"') + '>' + face + (on ? BADGE : '') + '</span>';
}
/* A card has no heading: its rows say what it is. The label stays for screen readers. */
export const card = (label, rows) => '<section class="kcard" aria-label="' + esc(label) + '">' + rows.filter(Boolean).join('') + '</section>';

/* ---------- Controls ---------- */
const dataAttrs = data => Object.entries(data || {}).map(([key, v]) => ' data-' + key + '="' + esc(v) + '"').join('');
const offAttrs = o => (o.disabled || o.locked ? ' disabled' : '') + (o.locked ? ' data-locked="true"' : '');
/* o.act and o.data: a switch that is not a setting of the page sends data-act instead of data-set. */
export const switchHtml = (k, o = {}) => '<button type="button" class="ksw" role="switch" ' + (o.act ? 'data-act="' + esc(o.act) + '"' + dataAttrs(o.data) : 'data-set="' + esc(k) + '"') + ' aria-checked="' + !!o.on + '" ' + (o.label ? 'aria-label="' + esc(o.label) + '"' : 'aria-labelledby="lbl-' + esc(k) + '"') + (o.desc ? ' aria-describedby="dsc-' + esc(k) + '"' : '') + offAttrs(o) + '><i></i></button>';
/* A setting that never changes: a lock and "Always on", no switch. */
export const lockHtml = () => '<span class="klock" role="img" tabindex="0" aria-label="Always on" data-tip>' + ic('lock') + '</span>';
/* A segmented choice. Each option: {v, name} and one of text (a short word or number), icon, or html. o.label names the group
   instead of the row's name; o.act sends data-act instead of data-set (a choice that is not a setting). */
export function segHtml(k, options, o = {}) {
 const cur = String(o.value);
 const named = o.label ? 'aria-label="' + esc(o.label) + '"' : 'aria-labelledby="lbl-' + esc(k) + '"';
 return '<div class="kseg' + (o.cls ? ' ' + o.cls : '') + '" role="radiogroup" ' + named + (o.desc ? ' aria-describedby="dsc-' + esc(k) + '"' : '') + '>' + options.map(opt => {
  const on = String(opt.v) === cur, face = opt.html || (opt.icon ? ic(opt.icon, 17) : esc(opt.text));
  return '<button type="button" role="radio" class="o' + (opt.text && !opt.icon && !opt.html ? ' t' : '') + '" ' + (o.act ? 'data-act="' + esc(o.act) + '"' : 'data-set="' + esc(k) + '"') + ' data-val="' + esc(opt.v) + '" aria-checked="' + on + '" tabindex="' + (on ? 0 : -1) + '" aria-label="' + esc(opt.name) + '" data-tip' + offAttrs(o) + '>' + face + '</button>';
 }).join('') + '</div>';
}
/* A dropdown: its button opens Banana's own menu with the choices given to `dropChoices`. */
const drops = new Map();
/* The choices a dropdown last drew, for its menu (and for tests). */
export const dropChoices = k => drops.get(k) || [];
export function dropHtml(k, choices, o = {}) {
 drops.set(k, choices);
 const cur = choices.find(c => String(c.v) === String(o.value)) || choices[0] || {label: ''};
 return '<button type="button" class="kdd' + (o.cls ? ' ' + o.cls : '') + '" data-drop="' + esc(k) + '" data-value="' + esc(o.value) + '" aria-haspopup="menu" aria-expanded="false" ' + (o.label ? 'aria-label="' + esc(o.label) + '"' : 'aria-labelledby="lbl-' + esc(k) + ' drop-' + esc(k) + '"') + (o.desc ? ' aria-describedby="dsc-' + esc(k) + '"' : '') + offAttrs(o) + '><span class="kddv" id="drop-' + esc(k) + '">' + (cur.html || esc(cur.label)) + '</span>' + ic('down', 16) + '</button>';
}
/* A slider with its value beside it. `out` is the id of the value, so a move can write it without a redraw. */
export function sliderHtml(k, o) {
 return '<span class="ksld' + (o.cls ? ' ' + o.cls : '') + '"><input type="range" data-set="' + esc(k) + '" min="' + o.min + '" max="' + o.max + '" step="' + (o.step || 1) + '" value="' + o.value + '"' + (o.id ? ' id="' + o.id + '"' : '') + (o.label ? ' aria-label="' + esc(o.label) + '"' : ' aria-labelledby="lbl-' + esc(k) + '"') + offAttrs(o) + '>' + (o.out ? '<output id="' + o.out + '">' + esc(o.text) + '</output>' : '') + '</span>';
}

/* ---------- Round buttons ---------- */
/* A 36 round button with its name in a tooltip and aria-label. o.data: more data-* attributes. o.kind: yes (yellow, the main
   answer), bare, dash (not set up yet). o.dot: needs you. o.badge: set up and on. o.state: working (turns, can't be pressed)
   or done (a check). o.keep: while working, aria-disabled instead of disabled, so the keyboard keeps its place. */
export function btnHtml(act, name, iconName, o = {}) {
 const cls = ['kib', o.kind, o.state === 'working' ? 'working' : ''].filter(Boolean).join(' ');
 const face = o.state === 'done' ? ic('check') : o.state === 'working' ? ic('refresh-cw').replace('<svg', '<svg class="spin"') : o.iconHtml || ic(iconName);
 const data = Object.entries(o.data || {}).map(([key, v]) => ' data-' + key + '="' + esc(v) + '"').join('');
 return '<button type="button" class="' + cls + '"' + (act ? ' data-act="' + esc(act) + '"' : '') + data + ' aria-label="' + esc(name) + '" data-tip' + (o.disabled || (o.state === 'working' && !o.keep) ? ' disabled' : o.state === 'working' ? ' aria-disabled="true"' : '') + (o.attrs || '') + '>' + face +
  (o.dot ? '<span class="kdot" aria-hidden="true"></span>' : '') + (o.badge ? BADGE : '') + '</button>';
}
/* The ··· button with a row's rare actions. */
export const moreHtml = (act, name, data) => btnHtml(act, name, 'more', {kind: 'bare', data, attrs: ' aria-haspopup="menu" aria-expanded="false"'});

/* ---------- Press once to ask ---------- */
/* Sign out, Disconnect, Clear and Remove ask first: the first press turns the button into its word with an x, a press on the
   word does it, and the x, Esc or a press on anything else takes it back. `act` and `data` are those of the real action. */
let asking = null;
const askId = (act, data) => act + '|' + JSON.stringify(data || {});
export const isAsking = () => asking !== null;
/* The question that is open now: one button's word, or none. */
export function setAsking(act, data) { asking = act === null ? null : askId(act, data); }
/* Whether the open question is the one of `act` with `data`. */
export const isAskingFor = (act, data) => asking === askId(act, data);
export function askHtml(act, name, word, iconName, data = {}, o = {}) {
 if (asking === askId(act, data)) {
  const attrs = Object.entries(data).map(([key, v]) => ' data-' + key + '="' + esc(v) + '"').join('');
  return '<span class="kask" role="group" aria-label="' + esc(name) + '"><button type="button" class="go" data-act="' + esc(act) + '"' + attrs + ' data-asked="1"' + (o.disabled ? ' disabled' : '') + '>' + esc(word) + '</button><button type="button" class="no" data-kit="keep" aria-label="Keep it" data-tip>' + ic('x', 16) + '</button></span>';
 }
 return btnHtml(null, name, iconName, {...o, attrs: ' data-ask="' + esc(askId(act, data)) + '"'});
}

/* ---------- Lists that open ---------- */
const openLists = new Set();
export const listOpen = id => openLists.has(id);
export function setListOpen(id, open, alone = false) {
 if (alone) openLists.clear();
 if (open) openLists.add(id); else openLists.delete(id);
}
export const chevronHtml = (id, name) => '<button type="button" class="kib bare kchev' + (listOpen(id) ? ' open' : '') + '" data-kit="list" data-list="' + esc(id) + '" aria-expanded="' + listOpen(id) + '" aria-label="' + esc(name) + '" data-tip>' + ic('down', 19) + '</button>';

/* ---------- A check that just finished ---------- */
const done = new Map();
export const isDone = key => done.has(key);
/* Shows the check on `key` for 1.6 seconds, then draws the window again. */
export function flashDone(key, redraw) {
 clearTimeout(done.get(key));
 done.set(key, setTimeout(() => { done.delete(key); redraw(); }, 1600));
}

/* ---------- Focus ---------- */
/* Focus that the window moves itself shows its ring only after a key: never after a click, also not when Settings was opened
   with the mouse. */
let byKeys = false;
if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') {
 document.addEventListener('keydown', e => { if (!['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) byKeys = true; }, true);
 document.addEventListener('pointerdown', () => { byKeys = false; }, true);
}
export const focusOpts = (o = {}) => ({...o, focusVisible: byKeys});
export const focusQuiet = (el, o) => { if (el && typeof el.focus === 'function') el.focus(focusOpts(o)); };

/* ---------- Wiring ---------- */
/* Once, for the Settings dialog. `redraw` draws the window again and puts focus back; `choose(k, v)` saves a dropdown's pick;
   `alone(id)` says whether opening list `id` closes the others. */
export function bindKit(dialog, {redraw, choose, alone = () => false}) {
 const tip = makeTip(dialog);
 dialog.addEventListener('click', e => {
  const t = e.target;
  const askBtn = t.closest('[data-ask]');
  if (askBtn && !askBtn.disabled) {
   e.stopPropagation();
   asking = askBtn.dataset.ask;
   tip.hide();
   redraw();
   focusQuiet(dialog.querySelector('.kask .go'));
   return;
  }
  if (t.closest('[data-kit="keep"]')) { e.stopPropagation(); takeBack(); return; }
  // The word does it once: the real action goes on to the page's handler with the question already gone. Until the answer
  // redraws the row the word is still there, and another press on it stops here.
  if (t.closest('.kask .go')) { if (asking === null) e.stopPropagation(); asking = null; return; }
  if (asking && !t.closest('.kask')) { asking = null; redraw(); }
  const list = t.closest('[data-kit="list"]');
  if (list) { e.stopPropagation(); setListOpen(list.dataset.list, !listOpen(list.dataset.list), alone(list.dataset.list)); redraw(); return; }
  const drop = t.closest('[data-drop]');
  if (drop && !drop.disabled) {
   e.stopPropagation();
   const k = drop.dataset.drop, choices = drops.get(k) || [];
   drop.setAttribute('aria-expanded', 'true');
   openMenu(drop, choices.map(c => ({id: String(c.v), label: c.label, icon: c.icon, checked: String(c.v) === drop.dataset.value})), {align: 'right', kind: 'kit', onPick: v => choose(k, v)});
  }
 }, true);
 // A press on another control takes a question back.
 dialog.addEventListener('pointerdown', e => { if (asking && !e.target.closest('.kask')) { asking = null; queueMicrotask(redraw); } }, true);
 dialog.addEventListener('keydown', e => {
  // Enter or Space still held from the press that asked doesn't answer the question: that takes a press of its own.
  if ((e.key === 'Enter' || e.key === ' ') && e.repeat && e.target.closest?.('.kask .go')) { e.preventDefault(); return; }
  if (e.key !== 'Escape') return;
  tip.hide();
  // Esc takes the question back and leaves Settings open.
  if (asking) { e.preventDefault(); e.stopPropagation(); takeBack(); }
 }, true);
 dialog.addEventListener('cancel', e => { if (asking) e.preventDefault(); });
 function takeBack() {
  const was = asking;
  asking = null;
  redraw();
  focusQuiet([...dialog.querySelectorAll('[data-ask]')].find(b => b.dataset.ask === was));
 }
}

/* The tooltip: one element inside the dialog (the open dialog covers the rest of the page), placed 8 below its control or
   above it where there is no room below, kept inside the window. Its words are the control's aria-label, and it is hidden
   from screen readers, which read the label itself. */
function makeTip(dialog) {
 let el = null, timer = 0, owner = null;
 const hide = () => { clearTimeout(timer); owner = null; if (el) el.hidden = true; };
 const show = target => {
  const text = target.dataset.say || target.getAttribute('aria-label');
  // A button whose menu is open: its name would cover the menu.
  if (!text || !target.isConnected || (target.getAttribute('aria-haspopup') === 'menu' && target.getAttribute('aria-expanded') === 'true')) return;
  if (!el || !el.isConnected) {
   el = document.createElement('div');
   el.className = 'ktip';
   el.setAttribute('aria-hidden', 'true');
   dialog.append(el);
  }
  el.textContent = text;
  el.classList.toggle('wide', target.dataset.tip === 'wide');
  el.hidden = false;
  // Rectangles are in visual pixels; left and top in the dialog's own CSS pixels (zoom).
  const win = dialog.querySelector('.setwin') || dialog;
  const z = win.offsetWidth ? win.getBoundingClientRect().width / win.offsetWidth : 1;
  const r = target.getBoundingClientRect(), w = win.getBoundingClientRect();
  el.style.maxWidth = Math.min(270, w.width / z - 16) + 'px';
  const tw = el.offsetWidth, th = el.offsetHeight;
  let top = r.bottom / z + 8;
  if (top + th > w.bottom / z - 4) top = r.top / z - 8 - th;
  // A wide mark's words start at the mark; a button's are centred under it.
  let left = target.dataset.tip === 'wide' ? r.left / z - 10 : (r.left + r.width / 2) / z - tw / 2;
  left = Math.max(w.left / z + 8, Math.min(left, w.right / z - tw - 8));
  el.style.left = left + 'px';
  el.style.top = Math.max(w.top / z + 4, Math.min(top, w.bottom / z - th - 4)) + 'px';
 };
 const arm = target => {
  if (target === owner) return;
  hide();
  owner = target;
  timer = setTimeout(() => show(target), 60);
 };
 dialog.addEventListener('pointerover', e => { const t = e.target.closest?.('[data-tip]'); if (t && e.pointerType !== 'touch') arm(t); });
 dialog.addEventListener('pointerout', e => { const t = e.target.closest?.('[data-tip]'); if (t && t === owner && !t.contains(e.relatedTarget)) hide(); });
 dialog.addEventListener('focusin', e => { const t = e.target.closest?.('[data-tip]'); if (t && t.matches(':focus-visible')) arm(t); else hide(); });
 dialog.addEventListener('focusout', hide);
 dialog.addEventListener('pointerdown', hide, true);
 dialog.addEventListener('scroll', hide, true);
 dialog.addEventListener('close', hide);
 return {hide};
}
