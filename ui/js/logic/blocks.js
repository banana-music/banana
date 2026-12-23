/* ---------- "Don't recommend" ----------
   The listener's list of songs and artists Banana must not pick by itself, and how a song is matched against it. Pure: no
   page or host imports. It only ever filters Banana's own picks; what the listener plays, queues or keeps in a playlist
   is never looked up here.
   An entry is {id, kind: 'song'|'artist', keys, title, artist, genre, until}. `until` is a time in ms, 0 for "until I undo it".
   Keys: l: local song id, a: Apple catalog id, s: SoundCloud link, t: artist and title, p: Apple artist id, n: artist name. */

import {guestCredit} from './artistCredits.js';

export const BLOCK_MAX = 500;
const DAY = 86400000;
export const BLOCK_LENGTHS = {'1w': 7 * DAY, '1m': 30 * DAY, '3m': 91 * DAY, forever: 0};
/* With "similar songs" on, one in this many of them is still picked. */
export const SIMILAR_KEEP = 4;
const LOCAL_ID = /^l\.[0-9a-f]{16}$/;
const FEATURING = /(?:\s+|\s*[([]\s*)(?:feat\.?|ft\.?|featuring)\s+(\S.*?)[)\]]?$/iu;
const GUEST_SPLIT = /\s*(?:,|&|\band\b)\s*/iu;
const norm = v => typeof v === 'string' ? v.normalize('NFC').replace(/\s+/g, ' ').trim().toLowerCase() : '';

/* The main artist and the guests named after "feat.". `albumArtist` is a local song's album artist, else ''. */
function artistsOf(s, albumArtist) {
 const performer = String(s?.performer || s?.artistName || '').trim();
 const main = String(albumArtist || '').trim();
 const line = performer || main;
 const feat = FEATURING.exec(line);
 const lead = main && (!performer || guestCredit(performer, main)) ? main : feat ? line.slice(0, feat.index).trim() : line;
 return {lead, guests: feat ? feat[1].split(GUEST_SPLIT).filter(Boolean) : []};
}
const credits = s => Array.isArray(s?.appleArtists) ? s.appleArtists.filter(c => c && typeof c === 'object') : [];
const titleKey = (s, lead) => {
 const title = norm(s?.title).replace(FEATURING, '');
 return title && lead ? 't:' + norm(lead) + '|' + title : '';
};
function ownKeys(s, link) {
 const catalog = s?.apple && typeof s.identity?.catalog === 'string' ? 'a:' + s.identity.catalog : '';
 return [LOCAL_ID.test(s?.id) ? 'l:' + s.id : '', catalog, link ? 's:' + link : ''].filter(Boolean);
}

/* What the menu action stores for a song or its artist. `facts` is {albumArtist, link, genre}. Null when the song says too little. */
export function blockEntry(kind, s, facts, length, now) {
 if (!s) return null;
 const {lead} = artistsOf(s, facts?.albumArtist);
 const span = Object.hasOwn(BLOCK_LENGTHS, length) ? BLOCK_LENGTHS[length] : BLOCK_LENGTHS['1w'];
 const until = span ? now + span : 0;
 let keys, title = '', artist = lead;
 if (kind === 'song') {
  title = String(s.title || '').trim();
  keys = [...ownKeys(s, facts?.link), titleKey(s, lead)].filter(Boolean);
 } else {
  const credit = credits(s)[0];
  artist = String(credit?.name || lead).trim();
  keys = [typeof credit?.id === 'string' ? 'p:' + credit.id : '', artist ? 'n:' + norm(artist) : ''].filter(Boolean);
 }
 if (!keys.length) return null;
 return {id: kind + ':' + keys[0], kind, keys, title: title.slice(0, 256), artist: artist.slice(0, 256), genre: norm(facts?.genre).slice(0, 256), until};
}

const active = (entry, now) => entry.until === 0 || entry.until > now;

/* The entry that keeps this song ('song') or its artists ('artist') out, or null. */
export function blockedBy(list, kind, s, facts, now) {
 if (!s || !Array.isArray(list) || !list.length) return null;
 const {lead, guests} = artistsOf(s, facts?.albumArtist);
 const keys = new Set(kind === 'song'
  ? [...ownKeys(s, facts?.link), titleKey(s, lead)]
  : [lead, ...guests, ...credits(s).map(c => c.name)].filter(Boolean).map(name => 'n:' + norm(name))
   .concat(credits(s).map(c => 'p:' + c.id)));
 return list.find(e => e.kind === kind && active(e, now) && e.keys.some(k => keys.has(k))) || null;
}
export const isBlocked = (list, s, facts, now) => !!(blockedBy(list, 'song', s, facts, now) || blockedBy(list, 'artist', s, facts, now));

/* Not on the list, but by the artist or in the genre of something that is. Banana has no closer measure of "similar". */
export function similarToBlocked(list, s, facts, now) {
 if (!s || !Array.isArray(list) || !list.length) return false;
 const {lead, guests} = artistsOf(s, facts?.albumArtist);
 const names = new Set([lead, ...guests, ...credits(s).map(c => c.name)].map(norm).filter(Boolean));
 const genre = norm(facts?.genre);
 return list.some(e => active(e, now) && (names.has(norm(e.artist)) || (!!genre && e.genre === genre)));
}

export const activeBlocks = (list, now) => (Array.isArray(list) ? list : []).filter(e => active(e, now));
/* Newest first. A choice made again replaces the old one; entries that ran out are dropped. */
export const addBlockEntry = (list, entry, now) => [entry, ...activeBlocks(list, now).filter(e => e.id !== entry.id)].slice(0, BLOCK_MAX);

/* The saved list, taken apart: only entries of the right shape come back. */
export function readBlocks(raw) {
 if (!Array.isArray(raw)) return [];
 const text = v => typeof v === 'string' ? v.slice(0, 256) : '';
 const out = [];
 for (const e of raw.slice(0, BLOCK_MAX)) {
  if (!e || typeof e !== 'object' || (e.kind !== 'song' && e.kind !== 'artist') || typeof e.id !== 'string') continue;
  const keys = Array.isArray(e.keys) ? e.keys.filter(k => typeof k === 'string' && k.length <= 600).slice(0, 8) : [];
  if (!keys.length || !Number.isFinite(e.until) || e.until < 0) continue;
  out.push({id: e.id.slice(0, 600), kind: e.kind, keys, title: text(e.title), artist: text(e.artist), genre: text(e.genre), until: e.until});
 }
 return out;
}
