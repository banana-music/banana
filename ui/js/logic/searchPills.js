import {countTagMatches, fold} from './searchDiscovery.js';

/* The Artist, Year and Genre pills under the search heading. A pill holds one value and filters the results exactly like the
   typed `artist:`, `year:` or `genre:` filter would (see search() in searchRanking.js); it never edits the search field. */
export const PILLS = [
 {field: 'artist', label: 'Artist', icon: 'mic', menu: 'Artists in these results', remove: 'Remove artist filter'},
 {field: 'year', label: 'Year', icon: 'calendar', menu: 'Years in these results', remove: 'Remove year filter'},
 {field: 'genre', label: 'Genre', icon: 'tag', menu: 'Genres in these results', remove: 'Remove genre filter'}
];
export const PILL_MIN_VALUES = 2;

export const emptyPills = () => ({artist: '', year: '', genre: ''});

/* The field tags the chosen pills stand for, leaving out `except`: the menu of a pill lists what the other pills leave. */
export function pillTags(pills, except = '') {
 return PILLS.filter(p => p.field !== except && pills[p.field]).map(p => ({field: p.field, value: pills[p.field]}));
}

function valuesOf(field, item) {
 if (field === 'artist') return [item.artist];
 if (field === 'year') return Number.isInteger(Number(item.year)) && Number(item.year) > 0 ? [String(Number(item.year))] : [];
 return [item.genre, ...(Array.isArray(item.genres) ? item.genres : [])];
}

/* The values a pill offers for these songs and albums, each with how many of them it matches (counted the way the filter
   matches, so the number is what the results shrink to), the most first and then A to Z. */
export function pillValues(field, items) {
 const seen = new Map();
 for (const item of items) {
  for (const raw of valuesOf(field, item)) {
   const value = String(raw ?? '').replace(/\s+/g, ' ').trim();
   const key = fold(value);
   if (key && !seen.has(key)) seen.set(key, value);
  }
 }
 const values = [...seen.values()];
 const counts = countTagMatches(field, values, items);
 return values
  .map((value, i) => ({value, count: counts[i]}))
  .filter(v => v.count > 0)
  .sort((a, b) => b.count - a.count || a.value.localeCompare(b.value));
}
