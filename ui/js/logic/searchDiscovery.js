import {plain, plainWords} from './searchText.js';
/* Search field tags, local genre browsing and real-data suggestions.
   Everything here is derived from fields Banana already has (local library metadata, Apple results and the lyrics
   matches the host or Apple answer with). */
export const FIELD_TAGS = [
 {field: 'artist', example: 'artist:"Daft Punk"'},
 {field: 'album', example: 'album:"Random Access Memories"'},
 {field: 'title', example: 'title:"Get Lucky"'},
 {field: 'genre', example: 'genre:Disco'},
 {field: 'year', example: 'year:2013'}
];
export const fold = s => plain(s ?? '');
const words = s => plainWords(s ?? '');
const wordHit = (word, query) => word === query || word.startsWith(query);
const TAGS = 'artist|album|title|genre|year|lyrics';
const NEXT = '(?:' + TAGS + ')\\s*:';
/* After the colon: a quoted value (an unfinished quote runs to the end of the input), a value that starts after spaces
   and runs to the next tag or the end, or a value that touches the colon and ends at whitespace (a lyrics: value that
   touches the colon runs on too). "lyrics :" may have a
   space before its colon. */
const TAG_RE = new RegExp('(^|\\s)(' + TAGS + ')(?::|(?<=lyrics)\\s+:)(?:\\s*"((?:\\\\.|[^"\\\\])*)(?:"|\\\\?$)|(?:\\s+|(?<=lyrics:))((?!' + NEXT + ')\\S+(?:\\s+(?!' + NEXT + ')\\S+)*)|((?!' + NEXT + ')\\S+))?', 'gi');
const unescapeValue = s => s.replace(/\\(.)/g, '$1');

/* Parses `artist:`, `album:`, `title:`, `genre:`, `year:` and `lyrics:` tags anywhere in the query. Spaces may follow
   the colon, an unquoted value then runs to the next tag or the end of the input (a year is one word); without a space it
   ends at whitespace. A lyrics: value is a line of a song, so it runs
   on with or without that space. Quoted values keep spaces and an unfinished quote takes the rest of the input. Unknown words with a colon stay ordinary
   free text. A known tag with no value is stripped from the free text; any `lyrics:` tag, even empty, searches lyrics
   only. `tags` keeps source offsets so an active filter chip can remove exactly its own token. */
export function parseSearchQuery(raw) {
 const text = String(raw ?? '');
 const tags = [], spans = [];
 let lyrics = false;
 TAG_RE.lastIndex = 0;
 let match;
 while ((match = TAG_RE.exec(text))) {
  const field = match[2].toLowerCase();
  const lead = match[1] || '';
  const start = match.index + lead.length;
  let end = match.index + match[0].length;
  let loose = match[4];
  // A year is one token even after spaces.
  if (field === 'year' && loose && /\s/.test(loose)) { const word = loose.split(/\s+/)[0]; end -= loose.length - word.length; loose = word; TAG_RE.lastIndex = end; }
  const value = (match[3] !== undefined ? unescapeValue(match[3]) : (loose ?? match[5] ?? '')).trim();
  spans.push({start, end});
  if (field === 'lyrics') lyrics = true;
  if (value) tags.push({field, value, raw: text.slice(start, end), start, end});
 }
 // Every known field token, including empty ones and lyrics, is removed from the ordinary free text.
 let freeText = text;
 for (let i = spans.length - 1; i >= 0; i--) {
  freeText = freeText.slice(0, spans[i].start) + ' ' + freeText.slice(spans[i].end);
 }
 freeText = freeText.replace(/\s+/g, ' ').trim();
 return {
  raw: text,
  freeText,
  tags,
  fields: tags.filter(t => t.field !== 'lyrics'),
  lyrics
 };
}

/* The text to look for in lyrics: what a `lyrics:` tag says, or else the ordinary text once it is long enough to be a
   line (three words, or four characters of a script written without spaces). Shorter text would match most songs. */
export function lyricText(raw) {
 const p = parseSearchQuery(raw);
 if (p.lyrics) {
  const value = p.tags.filter(t => t.field === 'lyrics').map(t => t.value).join(' ');
  return plain(value).length >= 2 ? value : '';
 }
 return words(p.freeText).length >= 3 || unspaced(p.freeText) ? p.freeText : '';
}
const unspaced = text => !/\s/.test(text.trim()) && text.trim().length >= 4 && /[\u3040-\u30ff\u3400-\u9fff\u0e00-\u0e7f]/.test(text);

/* Apple picks its own matching line, which may share a single word with what was typed. Unless a lyrics: tag asks for
   lyrics, the line must hold two different typed words; the last one may still be half typed. */
export function lyricHolds(raw, line) {
 const p = parseSearchQuery(raw);
 if (p.lyrics) return true;
 const joined = s => words(String(s ?? '').replace(/['\u2019]/g, ''));
 if (unspaced(p.freeText)) return String(line ?? '').includes(p.freeText.trim());
 const typed = joined(p.freeText), have = joined(line);
 const held = typed.filter((t, i) => have.some(h => h === t || (i === typed.length - 1 && t.length >= 3 && h.startsWith(t))));
 return new Set(held).size >= 2;
}

export function fieldTag(field, value) {
 const text = String(value ?? '').trim();
 if (!/[\s"\\]/.test(text)) return field + ':' + text;
 return field + ':"' + text.replace(/\\/g, '\\\\').replace(/"/g, '\\"') + '"';
}

export function removeFieldTag(raw, index) {
 const text = String(raw ?? '');
 const tag = parseSearchQuery(text).tags[index];
 if (!tag) return text;
 return (text.slice(0, tag.start) + ' ' + text.slice(tag.end)).replace(/\s+/g, ' ').trim();
}

function coversWords(target, qWords) {
 const targetWords = words(target);
 if (!targetWords.length || !qWords.length) return false;
 const used = new Set();
 for (const q of qWords) {
  let found = false;
  for (let i = 0; i < targetWords.length; i++) {
   if (!used.has(i) && wordHit(targetWords[i], q)) { used.add(i); found = true; break; }
  }
  if (!found) return false;
 }
 return true;
}

export function parseYearFilter(value) {
 const m = /^(\d{4})(?:(?:\.\.|-)(\d{4}))?$/.exec(String(value ?? '').trim());
 if (!m) return null;
 const from = +m[1], to = m[2] ? +m[2] : from;
 if (from < 1000 || from > 2999 || to < 1000 || to > 2999 || from > to) return null;
 return {from, to};
}

function textFields(kind, item, field) {
 if (field === 'title') return kind === 'artist' ? [] : [kind === 'playlist' ? item.name : item.title];
 if (field === 'artist') return kind === 'artist' ? [item.name] : kind === 'song' || kind === 'album' ? [item.artist, item.albumArtist] : [];
 if (field === 'album') return kind === 'song' ? [item.album] : kind === 'album' ? [item.title] : [];
 if (field === 'genre') return [item.genre, ...(Array.isArray(item.genres) ? item.genres : [])];
 return [];
}

export function tagMatches(kind, item, tag) {
 if (tag.field === 'year') {
  const range = parseYearFilter(tag.value);
  if (!range) return false;
  const year = Number(item.year);
  return Number.isInteger(year) && year >= range.from && year <= range.to;
 }
 const fields = textFields(kind, item, tag.field).map(v => String(v ?? '')).filter(v => fold(v));
 if (!fields.length) return false;
 const qWords = words(tag.value);
 return qWords.length > 0 && fields.some(text => coversWords(text, qWords));
}

/* For each value, how many items tagMatches() would accept for {field, value}. The items are walked once, not once per
   value: a large library offers hundreds of artists over thousands of songs. */
export function countTagMatches(field, values, items) {
 if (field === 'year') {
  const years = new Map();
  for (const item of items) { const y = Number(item.year); years.set(y, (years.get(y) || 0) + 1); }
  return values.map(value => {
   const range = parseYearFilter(value);
   if (!range) return 0;
   let n = 0;
   for (const [y, count] of years) if (Number.isInteger(y) && y >= range.from && y <= range.to) n += count;
   return n;
  });
 }
 // Items with the same text in the field match the same values, so each distinct text is checked once.
 const groups = new Map();
 for (const item of items) {
  const fields = textFields(item.kind, item, field).map(v => String(v ?? '')).filter(v => fold(v));
  if (!fields.length) continue;
  const key = fields.join('\u0000');
  const group = groups.get(key);
  if (group) group.n++;
  else groups.set(key, {fields, n: 1});
 }
 // A value can only match a text that has a word starting with the value's first word.
 const byFirst = new Map();
 const queries = values.map(value => words(value));
 queries.forEach((qWords, i) => {
  if (!qWords.length) return;
  const list = byFirst.get(qWords[0]);
  if (list) list.push(i);
  else byFirst.set(qWords[0], [i]);
 });
 const counts = values.map(() => 0);
 for (const {fields, n} of groups.values()) {
  const candidates = new Set();
  for (const text of fields) {
   for (const word of words(text)) {
    for (let end = 1; end <= word.length; end++) for (const i of byFirst.get(word.slice(0, end)) || []) candidates.add(i);
   }
  }
  for (const i of candidates) if (fields.some(text => coversWords(text, queries[i]))) counts[i] += n;
 }
 return counts;
}

export function matchesAllFields(kind, item, tags) {
 if (!tags || !tags.length) return true;
 return tags.every(tag => tagMatches(kind, item, tag));
}

/* Local album genres as real browse choices, grouped case-insensitively without changing the supplied tag text. */
export function localGenres(albums, limit = 16) {
 const byKey = new Map();
 for (const album of albums || []) {
  const name = typeof album?.genre === 'string' ? album.genre.replace(/\s+/g, ' ').trim() : '';
  const key = fold(name);
  if (!key) continue;
  const cur = byKey.get(key);
  if (cur) cur.count++;
  else byKey.set(key, {key, name, count: 1});
 }
 return [...byKey.values()].sort((a, b) => b.count - a.count || a.name.localeCompare(b.name)).slice(0, limit);
}

function suggestionRank(text, q, qWords) {
 const t = fold(text);
 if (!t || t === q) return 0;
 if (t.startsWith(q)) return 4;
 if ((' ' + t).includes(' ' + q)) return 3;
 const targetWords = t.split(' ');
 const used = new Set();
 for (const w of qWords) {
  let found = false;
  for (let i = 0; i < targetWords.length; i++) {
   if (!used.has(i) && wordHit(targetWords[i], w)) { used.add(i); found = true; break; }
  }
  if (!found) return 0;
 }
 return 2;
}

/* Apple Music is asked for the ordinary text and for the artist:, title: and album: values, which it can find songs by. A
   year or a genre alone is no search text. A lyrics: tag asks for its own words. The page filters the answer as it
   filters every other song. */
export function appleText(raw) {
 const p = parseSearchQuery(raw);
 if (p.lyrics) return lyricText(raw);
 return [p.freeText, ...p.fields.filter(t => NAMED_FIELDS.includes(t.field)).map(t => t.value)].filter(Boolean).join(' ');
}
const NAMED_FIELDS = ['artist', 'title', 'album'];
/* Whether a parsed query can have suggestions at all: not for lyrics:, and not for a year or genre search. */
export const canSuggest = parsed => !parsed.lyrics && parsed.fields.every(t => NAMED_FIELDS.includes(t.field));

/* The rows whose name does not suit the last text typed. The page asks again for every answer that comes in, with the same rows for
   the songs on this PC (views/search.js). */
let unsuited = new WeakSet(), unsuitedFor = '';

/* Real title/name suggestions from loaded local and Apple items. Never invents queries or completions. With
   artist:, album: or title: tags only the items that match them are offered; a year or genre search offers none. */
export function suggestions(data, raw, limit = 5, source = 'all') {
 const parsed = parseSearchQuery(raw);
 if (!canSuggest(parsed)) return [];
 const q = fold(parsed.freeText), qWords = q.split(' ').filter(Boolean);
 if (!q && !parsed.fields.length) return [];
 // What lands after the songs (`scOnly`) adds no suggestion: that row is above the results and would push them down.
 const sourceOk = x => !x.scOnly && (source === 'all' || (x.srcs ? x.srcs.includes(source) : x.src === source));
 if (unsuitedFor !== q) { unsuitedFor = q; unsuited = new WeakSet(); }
 const candidates = [];
 const add = (kind, item, label, pop) => {
  if (unsuited.has(item)) return;
  const text = String(label ?? '').trim();
  if (text && matchesAllFields(kind, item, parsed.fields)) candidates.push({kind, item, label: text, pop: Number(pop) || 0});
 };
 for (const x of data?.songs || []) if (sourceOk(x)) add('song', x, x.title, x.pop);
 for (const x of data?.artists || []) if (sourceOk(x)) add('artist', x, x.name, x.pop);
 for (const x of data?.albums || []) if (sourceOk(x)) add('album', x, x.title, x.pop);
 for (const x of data?.playlists || []) if (x.src === 'library' || sourceOk(x)) add('playlist', x, x.name ?? x.title, x.pop);
 const seen = new Set(), out = [];
 for (const item of candidates) {
  const key = fold(item.label);
  if (!key || seen.has(key)) continue;
  const rank = q ? suggestionRank(item.label, q, qWords) : 1;
  if (!rank) { unsuited.add(item.item); continue; }
  seen.add(key);
  out.push({...item, rank});
 }
 out.sort((a, b) => b.rank - a.rank || b.pop - a.pop || a.label.localeCompare(b.label));
 return out.slice(0, limit).map(({kind, label}) => ({kind, label, query: label}));
}
