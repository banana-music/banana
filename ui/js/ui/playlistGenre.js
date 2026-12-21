import {colOf, ensureCol, viewOn} from '../appleBrowse.js';
import {hasOp, send} from '../host.js';
import {cleanGenre} from '../logic/appleWire.js';
import {genreKey} from '../logic/genreTiles.js';
import {filterPlaylistGenres, playlistGenreOptions, setPlaylistGenre} from '../logic/playlistGenres.js';
import {clamp} from '../logic/util.js';
import {renderView} from '../views/index.js';
import {zoomFactor} from '../shellZoom.js';
import {save, store} from '../state.js';
import {$, esc} from './dom.js';
import {icon} from './icons.js';
import {closeMenu} from './menu.js';

const PANEL = 'playlistGenrePicker';
const OPTIONS = 'playlistGenreOptions';
let source = null;
let picker = null;
let requestedKey = null;

export function onPlaylistGenre({key, genre} = {}) {
 if (typeof key !== 'string') return;
 const previous = store.playlistGenres.get(key);
 const next = cleanGenre(genre);
 setPlaylistGenre(store.playlistGenres, key, next);
 if (key === source?.key && previous !== next) renderView({keepFocus: true});
}

export function savePlaylistGenre(key, genre) {
 setPlaylistGenre(store.playlistGenres, key, genre);
 if (hasOp('setPlaylistGenre')) send('setPlaylistGenre', {key, genre});
 else save();
}

export function beginPlaylistGenreRender() { source = null; }

export function playlistGenreChip(key, genres) {
 if (!key) return '';
 source = {key, genres};
 if (viewOn('genres')) ensureCol('genres');
 const selected = store.playlistGenres.get(key);
 return '<button type="button" class="chip plgenrechip" data-act="playlistGenre" data-fk="playlistGenre" aria-haspopup="dialog" aria-expanded="false"' +
  (selected ? ' aria-label="Change playlist genre: ' + esc(selected) + '"' : '') + '>' +
  (selected ? esc(selected) : icon('plus') + "What's the Genre?") + '</button>';
}

function placePicker() {
 if (!picker) return;
 const {panel, anchor} = picker;
 const rect = anchor.getBoundingClientRect();
 const zoom = zoomFactor(store.settings.zoom) || 1;
 const width = innerWidth / zoom;
 const height = innerHeight / zoom;
 panel.style.width = Math.max(0, Math.min(272, width - 16)) + 'px';
 const left = rect.left / zoom, bottom = rect.bottom / zoom, top = rect.top / zoom;
 const below = height - bottom - 14, above = top - 14;
 const pickAbove = below < 250 && above > below;
 panel.style.maxHeight = Math.max(0, Math.min(350, height - 16, pickAbove ? above : below)) + 'px';
 panel.style.left = clamp(left, 8, Math.max(8, width - panel.offsetWidth - 8)) + 'px';
 const y = pickAbove ? top - 6 - panel.offsetHeight : bottom + 6;
 panel.style.top = clamp(y, 8, Math.max(8, height - panel.offsetHeight - 8)) + 'px';
}

export function afterPlaylistGenreRender(view) {
 const key = source?.key ?? null;
 if (key !== requestedKey) {
  if (!key) requestedKey = null;
  else if (hasOp('requestPlaylistGenre') && send('requestPlaylistGenre', {key}) !== null) requestedKey = key;
 }

 if (!picker) return;
 const next = source?.key === picker.key && view.querySelector('[data-act="playlistGenre"]');
 if (!next) { closePicker(); return; }
 picker.anchor = next;
 next.setAttribute('aria-expanded', 'true');
 next.setAttribute('aria-controls', PANEL);
 placePicker();
}

function closePicker(refocus = false) {
 if (!picker) return;
 const {anchor, panel, controller} = picker;
 picker = null;
 controller.abort();
 panel.remove();
 anchor.setAttribute('aria-expanded', 'false');
 anchor.removeAttribute('aria-controls');
 if (refocus) anchor.focus({preventScroll: true});
}

function select(index) {
 const {key, choices} = picker;
 const choice = choices[index];
 if (choice === undefined) return;
 savePlaylistGenre(key, choice);
 closePicker(true);
 renderView({keepFocus: true});
}

function highlight(index, scroll = false) {
 const {input, list, choices} = picker;
 if (picker.active >= 0) list.children[picker.active]?.classList.remove('active');
 picker.active = index;
 const item = choices[index] !== undefined && list.children[index];
 if (!item) { input.removeAttribute('aria-activedescendant'); return; }
 item.classList.add('active');
 input.setAttribute('aria-activedescendant', item.id);
 if (scroll) item.scrollIntoView({block: 'nearest'});
}

function drawOptions() {
 const {input, list, selected, options, status} = picker;
 const choices = filterPlaylistGenres(options, input.value);
 if (!input.value.trim() && selected) choices.push(null);
 picker.choices = choices;
 picker.active = -1;
 list.innerHTML = choices.map((name, index) => {
  const chosen = name !== null && genreKey(name) === genreKey(selected);
  return '<div role="option" id="playlistGenreOption' + index + '" data-option="' + index +
   '" aria-selected="' + chosen + '">' + esc(name ?? 'Remove genre') + (chosen ? icon('check') : '') + '</div>';
 }).join('');
 list.scrollTop = 0;
 status.textContent = choices.length ? '' : 'No matching genres';
 highlight(-1);
 placePicker();
}

export function openPlaylistGenre(anchor) {
 if (picker) { closePicker(true); return; }
 if (!source) return;
 closeMenu();
 const {key, genres} = source;
 // Keep the current rows in place while the user is searching or pointing at them.
 const selected = store.playlistGenres.get(key) || '';
 const apple = colOf('genres')?.items.filter(item => item.kind === 'card' && item.ref.kind === 'genre').map(item => item.title) || [];
 const options = playlistGenreOptions(genres(), apple, selected);
 const panel = document.createElement('div');
 panel.className = 'menu plgenremenu';
 panel.id = PANEL;
 panel.setAttribute('role', 'dialog');
 panel.setAttribute('aria-label', 'Playlist genre');
 panel.innerHTML = '<label class="sr" for="playlistGenreSearch">Search genres</label>' +
  '<input id="playlistGenreSearch" type="text" role="combobox" aria-autocomplete="list" aria-controls="' + OPTIONS +
  '" aria-expanded="true" placeholder="Search genres" maxlength="96" autocomplete="off" spellcheck="false">' +
  '<div class="plgenreoptions" id="' + OPTIONS + '" role="listbox" aria-label="Genres"></div><div class="plgenrestat" role="status"></div>';
 document.body.appendChild(panel);
 const input = panel.querySelector('input');
 const list = panel.querySelector('[role="listbox"]');
 const status = panel.querySelector('[role="status"]');
 const controller = new AbortController();
 const {signal} = controller;
 picker = {anchor, panel, key, selected, options, input, list, status, controller, choices: [], active: -1};
 anchor.setAttribute('aria-expanded', 'true');
 anchor.setAttribute('aria-controls', PANEL);
 drawOptions();
 input.addEventListener('input', drawOptions, {signal});
 input.addEventListener('keydown', e => {
  if (e.isComposing) return;
  if (e.key === 'Tab') { closePicker(true); return; }
  if (!['Escape', 'Enter', 'ArrowDown', 'ArrowUp'].includes(e.key)) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.key === 'Escape') { closePicker(true); return; }
  if (e.key === 'Enter') { select(picker.active < 0 ? 0 : picker.active); return; }
  const n = picker.choices.length;
  if (!n) return;
  const active = picker.active;
  const next = e.key === 'ArrowDown' ? Math.min(active + 1, n - 1) : active <= 0 ? n - 1 : active - 1;
  highlight(next, true);
 }, {signal});
 list.addEventListener('pointerdown', e => { if (e.target.closest('[data-option]')) e.preventDefault(); }, {signal});
 list.addEventListener('click', e => {
  const row = e.target.closest('[data-option]');
  if (row) select(Number(row.dataset.option));
 }, {signal});
 document.addEventListener('pointerdown', e => {
  if (!panel.contains(e.target) && !picker.anchor.contains(e.target)) closePicker();
 }, {signal, capture: true});
 document.addEventListener('focusin', e => {
  if (!panel.contains(e.target) && e.target !== picker.anchor) closePicker();
 }, {signal});
 window.addEventListener('resize', placePicker, {signal});
 document.addEventListener('scroll', e => {
  if (!panel.contains(e.target)) placePicker();
 }, {signal, capture: true});
 input.focus({preventScroll: true});
}
