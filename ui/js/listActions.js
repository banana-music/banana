import {clearListQuery, nextSortState, rowTypeText, setListQuery, sortStateOf, typeAhead} from './logic/listTools.js';
import {save, store} from './state.js';
import {renderView} from './views/index.js';

/* Actions for per-list sort, filter and type-ahead. Kept outside views so the Apple and local tables share one path. */

function findListInput(key) {
  const list = typeof document.querySelectorAll === 'function' ? [...document.querySelectorAll('input[data-list-filter]')] : [];
  return list.find(el => el.dataset && el.dataset.listFilter === key) || null;
}

function focusFilter(key) {
  const input = findListInput(key);
  if (input && typeof input.focus === 'function') input.focus();
  return input;
}

export function applyListSort(key, field) {
  const next = nextSortState(sortStateOf(store.listSort, key), field);
  if (!next.key) return false;
  store.listSort = {...store.listSort, [key]: next};
  save();
  typeAhead.reset();
  renderView({keepFocus: true});
  return true;
}

export function resetListSort(key) {
  if (!sortStateOf(store.listSort, key).key) return false;
  const next = {...store.listSort};
  delete next[key];
  store.listSort = next;
  save();
  typeAhead.reset();
  renderView({keepFocus: true});
  focusFilter(key);
  return true;
}

export function clearListFilter(key) {
  clearListQuery(key);
  typeAhead.reset();
  renderView({keepFocus: true});
  focusFilter(key);
  return true;
}

export function onListFilterInput(t) {
  if (!t || !t.dataset || typeof t.dataset.listFilter !== 'string') return false;
  const key = t.dataset.listFilter;
  const start = typeof t.selectionStart === 'number' ? t.selectionStart : null;
  const end = typeof t.selectionEnd === 'number' ? t.selectionEnd : null;
  setListQuery(key, t.value);
  typeAhead.reset();
  renderView({keepFocus: true});
  const input = focusFilter(key);
  if (input && start !== null && typeof input.setSelectionRange === 'function') {
    try { input.setSelectionRange(start, end === null ? start : end); } catch { /* not a text selection */ }
  }
  return true;
}

/* Input and compositionend both pass through here: an input event during an IME composition never redraws or drops the
   field, and compositionend applies the finished text. */
export function onListFilterEvent(e) {
  const t = e && e.target;
  if (!t || !t.dataset || typeof t.dataset.listFilter !== 'string') return false;
  if (e.type === 'input' && e.isComposing) return false;
  return onListFilterInput(t);
}

export function listFilterKey(e, t) {
  if (!t || !t.dataset || typeof t.dataset.listFilter !== 'string') return false;
  const key = t.dataset.listFilter;
  if (e.key === 'Escape') {
    if (typeof e.preventDefault === 'function') e.preventDefault();
    clearListQuery(key);
    typeAhead.reset();
    renderView({keepFocus: true});
    focusFilter(key);
    return true;
  }
  if (e.key === 'Enter') {
    const bar = typeof t.closest === 'function' ? t.closest('.listtools') : null;
    const next = bar && bar.nextElementSibling;
    const row = next && typeof next.querySelector === 'function' ? next.querySelector('tbody tr') : null;
    if (row && typeof row.focus === 'function') {
      if (typeof e.preventDefault === 'function') e.preventDefault();
      row.focus();
      return true;
    }
  }
  return false;
}

export function listToolsAction(act, b) {
  const key = b && b.dataset ? b.dataset.list : '';
  if (!key) return false;
  if (act === 'listSort') return applyListSort(key, b.dataset.sort), true;
  if (act === 'listSortReset') return resetListSort(key), true;
  if (act === 'listClearFilter') return clearListFilter(key), true;
  return false;
}

/* Typing a printable character while a track row has focus jumps to the next row whose title or artist starts with the
   typed letters; typing again quickly extends the search. main.js resolves app-wide shortcuts (M, L, ?, / and chords)
   before calling this, so those shortcuts still work on a focused row while ordinary printable keys start navigation. */
export function rowTypeAheadKey(t, e) {
  if (!t || typeof t.matches !== 'function' || !t.matches('.tt tbody tr')) return false;
  if (e.ctrlKey || e.metaKey || e.altKey) return false;
  const raw = typeof e.key === 'string' ? e.key : '';
  if ([...raw].length !== 1 || raw === ' ' || raw === '/' || /\s/.test(raw)) return false;
  const table = typeof t.closest === 'function' ? t.closest('table') : null;
  const rows = table && typeof table.querySelectorAll === 'function' ? [...table.querySelectorAll('tbody tr')] : [];
  if (!rows.length) return false;
  const labels = rows.map(r => rowTypeText(r));
  const current = rows.indexOf(t);
  const idx = typeAhead.step(labels, current, raw);
  if (typeof e.preventDefault === 'function') e.preventDefault();
  if (idx >= 0 && idx !== current && typeof rows[idx].focus === 'function') rows[idx].focus();
  return true;
}
