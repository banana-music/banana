/* The searchable form of a title or name: lower case, without accents, punctuation as single spaces. Search compares
   thousands of these for each letter typed, so each is worked out once and kept. It depends on the text alone, so a
   renamed or new song can never be matched by its old form. */
export const TEXT_CACHE_MAX = 200000;
const cache = new Map();
function entry(s) {
 const key = String(s);
 let e = cache.get(key);
 if (!e) {
  // Starting over keeps a very long session from holding every text it ever saw.
  if (cache.size >= TEXT_CACHE_MAX) cache.clear();
  const text = key.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '')
   .replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
  e = {text, words: null};
  cache.set(key, e);
 }
 return e;
}
export const plain = s => entry(s).text;
/* The words of plain(s). The list is shared between callers, so it is frozen. */
export function plainWords(s) {
 const e = entry(s);
 return e.words || (e.words = Object.freeze(e.text.split(' ').filter(Boolean)));
}
