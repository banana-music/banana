/* Pure list tools: per-list sorting, filtering, saved order and type-ahead.
   No page state lives here; views and the Apple browse layer read the live query and saved sort map passed in. */
export const LIST_SORT_FIELDS = ['title', 'artist', 'album', 'time'];
export const LIST_SORT_DIRS = ['asc', 'desc'];
export const LIST_QUERY_MAX = 128;
export const LIST_SAVED_MAX = 400;
export const TYPE_AHEAD_MS = 700;

const UNSAFE_KEYS = new Set(['__proto__', 'constructor', 'prototype']);
/* Apple library references are private to the connected account and this session. A sort key that names one
   (view:library.kind.id, e.g. playlistTracks:library.playlist.x) stays in memory only and is never written or read back. */
const APPLE_LIBRARY_LIST_KEY = /(?:^|:)library\.(?:album|playlist|artist|shelf)\./;
/* A Spotify playlist's sort names the playlist, which can be private: it stays in memory too. */
const SPOTIFY_LIST_KEY = /^spotifyPlaylist:/;
const keyOk = k => typeof k === 'string' && k.length > 0 && k.length <= 240 && !UNSAFE_KEYS.has(k) && !APPLE_LIBRARY_LIST_KEY.test(k) && !SPOTIFY_LIST_KEY.test(k);

export function cleanSortValue(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const key = typeof raw.key === 'string' && LIST_SORT_FIELDS.includes(raw.key) ? raw.key : '';
  if (!key) return null;
  return {key, dir: raw.dir === 'desc' ? 'desc' : 'asc'};
}

/* The saved list order is small and validated on read: only known sort keys and directions survive. */
export function cleanListSort(raw) {
  const out = {};
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return out;
  let n = 0;
  for (const [k, v] of Object.entries(raw)) {
    if (!keyOk(k)) continue;
    const clean = cleanSortValue(v);
    if (!clean) continue;
    out[k] = clean;
    if (++n >= LIST_SAVED_MAX) break;
  }
  return out;
}
/* The persisted copy drops account-library list keys (cleanListSort already refuses them); the live map may still hold
   the current session's choice for those lists. */
export const persistentListSort = raw => cleanListSort(raw);

export function sortStateOf(map, key) {
  return cleanSortValue(map && typeof map === 'object' ? map[key] : null) || {key: '', dir: 'asc'};
}

/* Clicking a header sorts it ascending; clicking the active header flips it once and again. */
export function nextSortState(current, field) {
  if (!LIST_SORT_FIELDS.includes(field)) return {key: '', dir: 'asc'};
  const dir = current && current.key === field && current.dir === 'asc' ? 'desc' : 'asc';
  return {key: field, dir};
}

/* ---------- Live filters (memory only, one per list key, never saved) ---------- */
const queries = new Map();
export function listQueryOf(key) { return queries.get(String(key)) || ''; }
export function setListQuery(key, value) {
  const k = String(key);
  const raw = String(value ?? '').slice(0, LIST_QUERY_MAX);
  if (!raw.trim()) { queries.delete(k); return; }
  if (queries.has(k)) queries.delete(k);
  queries.set(k, raw);
  while (queries.size > LIST_SAVED_MAX) queries.delete(queries.keys().next().value);
}
export function clearListQuery(key) { queries.delete(String(key)); }
export function clearAllListQueries() { queries.clear(); }

/* ---------- Text, filtering and sorting ---------- */
export function normalizeListValue(v) {
  return String(v ?? '').toLocaleLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/\s+/g, ' ').trim();
}
export function listQueryTokens(query) {
  const q = normalizeListValue(query);
  return q ? q.split(' ').filter(Boolean) : [];
}
export function filterListItems(items, query, textOf) {
  const tokens = listQueryTokens(query);
  if (!tokens.length) return items.slice();
  const read = typeof textOf === 'function' ? textOf : () => '';
  return items.filter((item) => {
    const hay = normalizeListValue(read(item));
    return tokens.every(t => hay.includes(t));
  });
}
// localeCompare with options makes a new collator for every pair: 80 ms to sort 1,000 songs. The first one costs 9 ms by
// itself, so it waits for a list that is sorted.
let names;
export function compareListValues(a, b, field) {
  if (field === 'time') return (Number(a) || 0) - (Number(b) || 0);
  names ??= new Intl.Collator(undefined, {sensitivity: 'base', numeric: true});
  return names.compare(String(a ?? ''), String(b ?? ''));
}
export function sortListItems(items, sort, fieldsOf) {
  const state = cleanSortValue(sort);
  if (!state) return items.slice();
  const read = typeof fieldsOf === 'function' ? fieldsOf : () => ({});
  const dir = state.dir === 'desc' ? -1 : 1;
  return items.map((item, index) => ({item, index, fields: read(item) || {}}))
    .sort((a, b) => {
      const d = compareListValues(a.fields[state.key], b.fields[state.key], state.key);
      if (d === 0) return a.index - b.index;
      return d * dir;
    })
    .map(x => x.item);
}

/* Filter first, then sort; total stays the whole list and filtered tells whether a query is active. */
export function arrangeListItems(items, opts = {}) {
  const query = typeof opts.query === 'string' ? opts.query : '';
  const sort = cleanSortValue(opts.sort) || {key: '', dir: 'asc'};
  const filtered = filterListItems(items, query, opts.textOf);
  const out = sortListItems(filtered, sort, opts.fieldsOf);
  return {items: out, total: items.length, shown: out.length, query, filtered: listQueryTokens(query).length > 0, sort};
}
export function arrangeList(key, items, sortMap, opts = {}) {
  return arrangeListItems(items, {...opts, query: listQueryOf(key), sort: sortStateOf(sortMap, key)});
}

/* Apple track rows: one shape for rendered rows and the play/queue order that follows the visible list. */
export const appleItemFields = it => {
  const t = (it && it.track) || {};
  return {title: String(t.title ?? ''), artist: String(t.artist ?? ''), album: String(t.album ?? ''), time: Number(t.durationMs) || 0};
};
export const appleItemText = it => {
  const f = appleItemFields(it);
  return [f.title, f.artist, f.album].filter(Boolean).join(' ');
};

/* ---------- Type-ahead ---------- */
export function rowTypeText(row) {
  if (!row || typeof row.querySelector !== 'function') return '';
  const titleEl = row.querySelector('.ti .tl') || row.querySelector('.tl');
  const artistEl = row.querySelector('.ti .ar');
  const title = titleEl && typeof titleEl.textContent === 'string' ? titleEl.textContent : '';
  const artist = artistEl && typeof artistEl.textContent === 'string' ? artistEl.textContent : '';
  return normalizeListValue(title + ' ' + artist);
}

export function createTypeAhead(resetMs = TYPE_AHEAD_MS) {
  let buffer = '', lastAt = 0, lastKey = '';
  const reset = () => { buffer = ''; lastAt = 0; lastKey = ''; };
  return {
    reset,
    buffer: () => buffer,
    /* labels: row text strings; current: focused row index or -1; key: one typed character; now: Date.now() */
    step(labels, current = -1, key = '', now = Date.now()) {
      const raw = typeof key === 'string' ? key : '';
      const chars = [...raw];
      if (chars.length !== 1 || /\s/.test(raw) || raw === ' ' || /[\u0000-\u001f\u007f]/.test(raw)) { reset(); return -1; }
      const lower = raw.toLocaleLowerCase();
      const stale = lastAt === 0 || now - lastAt > resetMs || now < lastAt;
      if (stale) { buffer = ''; lastKey = ''; }
      const repeat = !stale && lastKey === lower && buffer.length === 1;
      if (repeat) buffer = lower;
      else buffer += lower;
      buffer = buffer.slice(-32) || lower;
      lastAt = now; lastKey = lower;
      const n = labels.length;
      if (!n) return -1;
      const start = (repeat || buffer.length === 1) ? current + 1 : current;
      for (let step = 0; step < n; step++) {
        const idx = ((start + step) % n + n) % n;
        const hay = normalizeListValue(labels[idx]);
        if (!hay) continue;
        if (hay.startsWith(buffer)) return idx;
        if (hay.split(' ').some(w => w.startsWith(buffer))) return idx;
      }
      return -1;
    }
  };
}
export const typeAhead = createTypeAhead();
