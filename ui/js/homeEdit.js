import {arrangeNames, cleanHomeOrder, rememberNames} from './logic/homeOrder.js';
import {BROWSE_LINES} from './logic/appleText.js';
import {sources} from './logic/searchSources.js';
import {motionReduced} from './motion.js';
import {route} from './router.js';
import {pcOrMac} from './shortcuts.js';
import {save, store} from './state.js';
import {$, esc} from './ui/dom.js';
import {icon} from './ui/icons.js';
import {homeServiceOrder, serviceMarkHtml} from './views/homeServices.js';
import {renderView} from './views/index.js';
import {bindListDrag, isDragging} from './views/sidebarMotion.js';

/* ---------- Edit mode on Home ----------
   Edit takes everything off Home and leaves the places Home is made of, each by its logo: the connected services, On this PC, and
   Jump back in while it holds songs from several sources (it belongs to no service then). A click on a logo opens its rows below
   it. Places and rows move by the drag of the sidebar playlists and Up next (views/sidebarMotion.js bindListDrag) or with Alt+Up
   and Alt+Down. The order is saved as names (logic/homeOrder.js) with the listener's settings.
   Edit mode reads the same places and rows Home draws (views/home.js), so it asks for nothing Home doesn't. */
export const HE = {on: false, open: new Set(), parts: [], timer: 0};
const FADE_MS = 140;

const saved = () => cleanHomeOrder(store.settings.homeOrder);
const order = () => saved() || {rows: {}};
function keep(next) {
 const o = cleanHomeOrder(next);
 if (o) store.settings.homeOrder = o; else delete store.settings.homeOrder;
 save();
}
const usualPlaces = parts => arrangeUsual(parts.map(p => p.id));
const arrangeUsual = ids => ['recent', ...homeServiceOrder(), 'local'].filter(id => ids.includes(id));

/* The rows of a place, or the places themselves ({key, title, html} and {id, ...}), in the listener's order. */
export function arrangeRows(place, rows) {
 const by = new Map(rows.map(r => [r.key, r]));
 return arrangeNames([...by.keys()], order().rows[place]).map(k => by.get(k));
}
export function arrangePlaces(parts) {
 const by = new Map(parts.map(p => [p.id, p]));
 return arrangeNames(usualPlaces(parts), order().places).map(id => by.get(id));
}

export const homeEditing = () => HE.on;
/* A redraw while something is dragged would drop it: it waits for the end of the drag, which draws anyway. */
export const homeEditHolds = () => HE.on && isDragging();
/* Going to another page ends Edit mode. */
export function leaveHomeEdit() { HE.on = false; clearTimeout(HE.timer); HE.timer = 0; $('#view').classList.remove('heout'); }

/* Whether there is anything to put in another order. */
const canEdit = parts => parts.length > 1 || (parts[0]?.rows.length || 0) > 1;
export function homeEditButton(parts) {
 HE.parts = parts;
 return canEdit(parts) ? '<div class="homebar"><button class="linkbtn" data-act="homeEdit" data-fk="homeEdit" aria-label="Edit Home">' + icon('edit') + 'Edit</button></div>' : '';
}

const MOVE = ' aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"';
const GRIP = '<span class="upgrip" aria-hidden="true"></span>';
const NAMES = {recent: 'Jump back in', local: BROWSE_LINES.local, apple: 'Apple Music', spotify: 'Spotify', soundcloud: 'SoundCloud'};
const nameOf = id => id === 'local' ? NAMES.local.replace('this PC', 'this ' + pcOrMac()) : NAMES[id];
const markHtml = id => id === 'recent' ? icon('clock') + '<span class="svcword">' + NAMES.recent + '</span>'
 : id === 'local' ? '<svg class="svcmark" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="' + sources.find(x => x.id === 'local').logo + '"/></svg>' + '<span class="svcword">' + esc(nameOf('local')) + '</span>'
 : serviceMarkHtml(id);
function placeHtml(p) {
 const open = HE.open.has(p.id) && p.rows.length > 0, id = esc(p.id);
 const mark = '<span class="svclock' + (p.id === 'apple' ? ' applelock' : '') + '">' + markHtml(p.id) + '</span>';
 const head = p.rows.length
  ? '<button class="hehead" data-act="homeEditOpen" data-id="' + id + '" data-fk="he:' + id + '" aria-label="' + esc(nameOf(p.id)) + '" aria-expanded="' + open + '" aria-controls="he-' + id + '"' + MOVE + '>' + GRIP + mark + '<span class="hechev">' + icon('down', 2) + '</span></button>'
  : '<div class="hehead" tabindex="0" data-id="' + id + '" data-fk="he:' + id + '"' + MOVE + '>' + GRIP + mark + '</div>';
 const rows = p.rows.map(r => '<li class="herow" tabindex="0" data-id="' + esc(r.key) + '" data-fk="he:' + id + ':' + esc(r.key) + '"' + MOVE + '>' + GRIP + '<span class="ellipsis">' + esc(r.title) + '</span></li>').join('');
 return '<li class="heplace' + (open ? ' open' : '') + '" data-id="' + id + '">' + head + (rows ? '<div class="hefold" id="he-' + id + '"><ul class="herows" data-place="' + id + '" aria-label="' + esc(nameOf(p.id)) + '">' + rows + '</ul></div>' : '') + '</li>';
}
export function homeEditHtml(parts) {
 HE.parts = parts;
 return '<h1 class="sr">Edit Home</h1><div class="hebar">' + (saved() ? '<button class="btn ghost" data-act="homeEditReset" data-fk="he-reset">Reset order</button>' : '') +
  '<button class="btn primary" data-act="homeEditDone" data-fk="he-done">Done</button></div><ul class="helist" aria-label="Home">' + parts.map(placeHtml).join('') + '</ul>';
}

/* ---------- In, out, open ---------- */
const focusKey = fk => $('#view').querySelector('[data-fk="' + CSS.escape(fk) + '"]')?.focus({preventScroll: true});
function turn(on) {
 if (HE.on === on || HE.timer) return;
 const v = $('#view');
 const go = () => {
  HE.timer = 0;
  v.classList.remove('heout');
  if (route.name !== 'home') return;
  HE.on = on;
  // One place has nothing to choose from, so its rows are there at once.
  if (on) HE.open = new Set(HE.parts.length === 1 ? [HE.parts[0].id] : []);
  renderView();
  $('#main').scrollTop = 0;
  focusKey(on ? 'he:' + HE.parts[0]?.id : 'homeEdit');
 };
 if (motionReduced()) { go(); return; }
 v.classList.add('heout');
 HE.timer = setTimeout(go, FADE_MS);
}
export function homeEditAction(act, el) {
 if (act === 'homeEdit') turn(true);
 else if (act === 'homeEditDone') turn(false);
 else if (act === 'homeEditReset') { keep(null); renderView({keepFocus: true}); announce('Order reset'); focusKey('he-done'); }
 else if (act === 'homeEditOpen') {
  const id = el.dataset.id, open = !HE.open.has(id);
  if (open) HE.open.add(id); else HE.open.delete(id);
  el.setAttribute('aria-expanded', String(open));
  el.closest('.heplace').classList.toggle('open', open);
 } // Home in the sidebar shows Home again.
 else if (HE.on && act === 'go' && el.dataset.route === 'home') turn(false);
 else return false;
 return true;
}
/* Escape is Done. */
export function homeEditKeys(e) {
 if (!HE.on || e.key !== 'Escape') return false;
 e.preventDefault();
 turn(false);
 return true;
}

/* ---------- Moving ---------- */
const announce = text => { const a = $('#announce'); if (a) a.textContent = text; };
/* `shown`: the names on screen in their new order; `place`: whose rows they are, or null for the places. */
export function setHomeOrder(place, shown) {
 const o = order(), part = place && HE.parts.find(p => p.id === place);
 if (place && !part) return;
 if (place) {
  const next = rememberNames(part.usual, o.rows[place], shown);
  keep({...o, rows: {...o.rows, [place]: next}});
 } else keep({...o, places: rememberNames(usualPlaces(HE.parts), o.places, shown)});
}
const titleOf = (place, id) => place ? HE.parts.find(p => p.id === place)?.rows.find(r => r.key === id)?.title : nameOf(id);
function moved(place, ids, id) {
 const title = titleOf(place, id);
 setHomeOrder(place, ids);
 renderView({keepFocus: true});
 announce((title || 'Row') + ' moved to position ' + (ids.indexOf(id) + 1) + ' of ' + ids.length);
}
/* Alt+Up and Alt+Down on a logo or a row. */
function step(el, delta) {
 const row = el.closest('.herow') || el.closest('.heplace'), box = row.parentElement;
 const ids = [...box.children].map(c => c.dataset.id), from = ids.indexOf(row.dataset.id), to = from + delta;
 if (to < 0 || to >= ids.length) return;
 ids.splice(to, 0, ids.splice(from, 1)[0]);
 moved(box.dataset.place || null, ids, row.dataset.id);
 focusKey(el.dataset.fk);
}

export function initHomeEdit() {
 const view = $('#view');
 const drag = {
  canDrag: homeEditing,
  press: e => !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey,
  skip: () => false,
  idOf: r => r.dataset.id,
  scroller: () => $('#main'),
  inset: () => ({top: ($('#topbar') ? $('#topbar').getBoundingClientRect().height : 0)}),
  // What was held back during the drag is drawn now.
  onCancel: () => queueMicrotask(() => { if (HE.on) renderView({keepFocus: true}); }),
  onDrop: (ids, box, info) => {
   if (!HE.on) return;
   if (info.from === info.to) renderView({keepFocus: true}); else moved(box.dataset.place || null, ids, info.id);
  }
 };
 bindListDrag(view, {...drag, row: '.herow', handle: '.herow', pitch: 44});
 bindListDrag(view, {...drag, row: '.heplace', handle: '.hehead', pitch: 72});
 view.addEventListener('keydown', e => {
  if (!HE.on || !e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return;
  const el = e.target.closest?.('.herow, .hehead');
  if (!el) return;
  e.preventDefault(); e.stopPropagation();
  step(el, e.key === 'ArrowUp' ? -1 : 1);
 });
}
