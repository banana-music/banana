/* ---------- Apple Music credits in an artist line ----------
   A song can credit several artists, and the page shows them in one line as Apple wrote it ("Loathe & NOWHERE2RUN",
   "Tyler, The Creator & Kali Uchis", "A feat. B"). The host sends each credited artist with its own id and, when Apple
   named it, its name. creditSegments cuts the line into plain text and the names it can place: each named artist links
   only the place where its own name is written, so a click on a name always opens that artist. Nothing is guessed:
   - a name is placed only where it stands alone (no letter or digit right before or after it), longest names first, so
     "Tyler, The Creator" is one name and never split at its comma;
   - an exact match is tried first, then one that differs only in letter case;
   - text no credit names stays plain, so a guest Apple did not credit, or a credit with no name, is never a wrong link;
   - when nothing could be placed and Apple credits one artist only, the whole line is that artist, unless the line reads
     like several artists (then it stays plain: one id cannot say which name it belongs to). */

export const MAX_CREDITS = 6;

/* What may follow the album artist's name in a track artist line that is that artist plus guests. */
const GUESTS = /^(?:\s*[,;]|\s+(?:&|\/|and|x|×|with|vs\.?|feat\.?|ft\.?|featuring)\s|\s*[([]\s*(?:with|feat|ft|featuring)\b)/iu;

/* True when a local song's track artist is the album artist plus guests ("A feat. B" on an album by A). */
export function guestCredit(performer, albumArtist) {
 const line = String(performer || ''), main = String(albumArtist || '');
 return !!main && line.slice(0, main.length).toLowerCase() === main.toLowerCase() && GUESTS.test(line.slice(main.length));
}
/* What separates the names of a track artist line, before and after one name. */
const BEFORE_NAME = /(?:^|[,;([]|\s(?:&|\/|and|x|×|with|vs\.?|feat\.?|ft\.?|featuring))\s*$/u;
const AFTER_NAME = /^\s*(?:$|[,;)\]([]|(?:&|\/|and|x|×|with|vs\.?|feat\.?|ft\.?|featuring)(?:\s|$))/u;

/* True when a track artist line names this artist as one of its artists, not just as part of a longer name. */
export function namesArtist(line, name) {
 const hay = String(line || '').toLowerCase(), needle = String(name || '').toLowerCase();
 if (!needle) return false;
 for (let at = hay.indexOf(needle); at >= 0; at = hay.indexOf(needle, at + 1)) {
  if (BEFORE_NAME.test(hay.slice(0, at)) && AFTER_NAME.test(hay.slice(at + needle.length))) return true;
 }
 return false;
}
const WORD = /[\p{L}\p{N}]/u;
/* Separators that mark a line of several artists. Used only to refuse a single unnamed credit, never to split names. */
const SEVERAL = /\s(?:&|and|x|×|with|vs\.?|feat\.?|ft\.?|featuring)\s|,\s|\s\/\s|;\s/iu;

const charBefore = (text, at) => at > 0 ? [...text.slice(Math.max(0, at - 2), at)].pop() : '';
const charAfter = (text, at) => at < text.length ? [...text.slice(at, at + 2)][0] : '';
const standsAlone = (text, a, b) => !WORD.test(charBefore(text, a)) && !WORD.test(charAfter(text, b));

/* Where name stands alone in text, outside the taken ranges: [start, end] or null. */
function place(text, name, taken) {
 const free = (a, b) => taken.every(([s, e]) => b <= s || a >= e);
 const scan = (hay, needle) => {
  for (let at = hay.indexOf(needle); at >= 0; at = hay.indexOf(needle, at + 1)) {
   const end = at + needle.length;
   if (standsAlone(text, at, end) && free(at, end)) return [at, end];
  }
  return null;
 };
 const exact = scan(text, name);
 if (exact) return exact;
 // Case only: lower-casing must keep every position where it was, or the match would land on other characters.
 const lt = text.toLowerCase(), ln = name.toLowerCase();
 return lt.length === text.length && ln.length === name.length ? scan(lt, ln) : null;
}

/* The line as [{text, id}] pieces in order; id is null for plain text. credits is [{id, name|null}] in Apple's order. */
export function creditSegments(text, credits) {
 const line = typeof text === 'string' ? text : '';
 if (!line) return [];
 const list = Array.isArray(credits) ? credits.slice(0, MAX_CREDITS) : [];
 const taken = [];
 const byLength = list.filter(c => c && c.name).slice().sort((a, b) => b.name.length - a.name.length);
 for (const c of byLength) {
  const at = place(line, c.name, taken);
  if (at) taken.push([at[0], at[1], c.id]);
 }
 if (!taken.length) {
  const sole = list.length === 1 ? list[0] : null;
  return sole && !SEVERAL.test(line) ? [{text: line, id: sole.id}] : [{text: line, id: null}];
 }
 taken.sort((a, b) => a[0] - b[0]);
 const out = [];
 let at = 0;
 for (const [s, e, id] of taken) {
  if (s > at) out.push({text: line.slice(at, s), id: null});
  out.push({text: line.slice(s, e), id});
  at = e;
 }
 if (at < line.length) out.push({text: line.slice(at), id: null});
 return out;
}
