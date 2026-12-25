/* ---------- The order of Home (pure) ----------
   Home is a list of places (a music service, On this PC, Jump back in while it holds songs from several sources), and a place
   is a list of rows. Both keep the order they always had until the listener moves one in Edit mode (js/homeEdit.js). What is
   saved is a list of names, never a title or a song: {places: [...], rows: {apple: [...], ...}}. A list is there only once
   something in it was moved. */
import {applyShownOrder} from './playlists.js';

export const HOME_PLACES = ['recent', 'apple', 'spotify', 'soundcloud', 'local'];
/* Apple names its groups itself and changes them, so a saved list is cut here: the names not on Home go first. */
export const HOME_ROWS_MAX = 80;

const names = v => Array.isArray(v) ? [...new Set(v.filter(k => typeof k === 'string' && k && k.length <= 200))].slice(0, HOME_ROWS_MAX) : [];
/* What was saved, or null when nothing was moved (or the saved value makes no sense). */
export function cleanHomeOrder(v) {
 if (!v || typeof v !== 'object') return null;
 const places = names(v.places).filter(id => HOME_PLACES.includes(id)), rows = {};
 for (const id of HOME_PLACES) { const list = names(v.rows?.[id]); if (list.length) rows[id] = list; }
 return places.length || Object.keys(rows).length ? {...(places.length ? {places} : {}), rows} : null;
}
/* `saved` with every name of `usual` in it. A name that was not there when the order was saved goes right behind the one it
   usually follows, or first. */
function filled(usual, saved) {
 const out = [...saved], have = new Set(saved);
 usual.forEach((k, i) => {
  if (have.has(k)) return;
  let at = -1;
  for (let j = i - 1; j >= 0 && at < 0; j--) at = out.indexOf(usual[j]);
  out.splice(at + 1, 0, k);
  have.add(k);
 });
 return out;
}
/* The names on Home now (`usual`, in their usual order) in the listener's order. */
export function arrangeNames(usual, saved) {
 if (!saved || !saved.length) return usual;
 const now = new Set(usual);
 return filled(usual, saved).filter(k => now.has(k));
}
/* The list to save after `shown` (the names on Home now) was put in a new order: names that are not on Home now keep their
   places. Null when that is the usual order again. */
export function rememberNames(usual, saved, shown) {
 const out = applyShownOrder(filled(usual, saved || []), shown);
 if (out.length === usual.length && out.every((k, i) => k === usual[i])) return null;
 const now = new Set(usual);
 for (let i = out.length - 1; i >= 0 && out.length > HOME_ROWS_MAX; i--) if (!now.has(out[i])) out.splice(i, 1);
 return out.slice(0, HOME_ROWS_MAX);
}
