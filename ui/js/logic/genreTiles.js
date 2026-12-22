import {fold} from './searchDiscovery.js';

/* Genre tiles on Home: what a tile shows and how a row pages. Pure functions, no page access.
   A tile has up to three covers. The most played album sits in the middle (f2, drawn on top), the second most played on the
   left (f1) and the third on the right (f3). With fewer than three albums the missing slots are left out, never repeated. */
export const PER_PAGE = 5;
export const MAX_COVERS = 3;

/* A break opportunity after every slash, so `Cantores/Compositores` wraps after the slash. */
export const zwsp = name => String(name ?? '').replace(/\//g, '/\u200B');

/* `per` is how many tiles a page shows: five, fewer when the window is too narrow for tiles of this size (genretiles.css). */
export const pageCount = (n, per = PER_PAGE) => Math.ceil(Math.max(0, n | 0) / Math.max(1, per | 0));
export const pageOf = (index, per = PER_PAGE) => Math.floor(Math.max(0, index | 0) / Math.max(1, per | 0));
export const clampPage = (page, n, per = PER_PAGE) => Math.min(Math.max(0, pageCount(n, per) - 1), Math.max(0, Number.isFinite(page) ? Math.trunc(page) : 0));
/* The tile indexes a page shows. */
export const pageRange = (page, n, per = PER_PAGE) => {
 const from = clampPage(page, n, per) * per;
 return [from, Math.min(n, from + per)];
};

/* Ranked covers (best first) to the three slots. Fewer than three: f1 and f2 (two), f2 alone (one), none (zero). */
export function fanSlots(ranked) {
 const [first, second, third] = (ranked || []).slice(0, MAX_COVERS);
 const slots = {};
 if (second) slots.f1 = second;
 if (first) slots.f2 = first;
 if (third) slots.f3 = third;
 return slots;
}

/* Album plays: the plays of its songs, all time. */
export const albumPlays = (album, plays) => (album && Array.isArray(album.songIds) ? album.songIds : [])
 .reduce((sum, id) => sum + (Number(plays && plays[id]) || 0), 0);

/* The albums played most, best first. Ties (and albums never played) keep the order given, so the same library always draws the
   same covers. `playedOnly` leaves out the albums never played, for a genre whose other covers come from a service. */
export function rankAlbums(albums, plays, limit = MAX_COVERS, {playedOnly = false} = {}) {
 return (albums || [])
  .map((album, order) => ({album, order, total: albumPlays(album, plays)}))
  .filter(x => !playedOnly || x.total > 0)
  .sort((a, b) => b.total - a.total || a.order - b.order)
  .slice(0, limit)
  .map(x => x.album);
}

export const genreKey = fold;

/* The genres of the local albums as tiles, with no cap: a name, the number of songs, and the albums played most. The genres
   with most songs come first; the same tag in another case or accent is one genre. */
export function localGenreTiles(albums, plays) {
 const by = new Map();
 for (const album of albums || []) {
  const name = typeof album?.genre === 'string' ? album.genre.replace(/\s+/g, ' ').trim() : '';
  const key = genreKey(name);
  if (!key) continue;
  let g = by.get(key);
  if (!g) { g = {key, name, songs: 0, albums: []}; by.set(key, g); }
  g.albums.push(album);
  g.songs += Array.isArray(album.songIds) ? album.songIds.length : 0;
 }
 return [...by.values()]
  .sort((a, b) => b.songs - a.songs || b.albums.length - a.albums.length || a.name.localeCompare(b.name))
  .map(g => ({key: g.key, name: g.name, songs: g.songs, albums: g.albums, ranked: rankAlbums(g.albums, plays)}));
}

/* "1 song", else "N songs". */
export const songsText = n => n + (n === 1 ? ' song' : ' songs');

/* The covers of an Apple genre: the albums played most come first, then the genre's chart, never the same album twice. */
export function mergeCovers(played, chart, limit = MAX_COVERS) {
 const out = [], seen = new Set();
 for (const c of [...(played || []), ...(chart || [])]) {
  if (!c || seen.has(c.key)) continue;
  seen.add(c.key);
  out.push(c);
  if (out.length >= limit) break;
 }
 return out;
}

/* The albums of a chart's songs in the chart's order: one per album and artist, songs without an album skipped. */
export function chartAlbums(items, limit = MAX_COVERS) {
 const out = [], seen = new Set();
 for (const it of items || []) {
  if (!it || it.kind !== 'song' || !it.track) continue;
  const album = String(it.track.album || '').trim(), artist = String(it.track.artist || '').trim();
  if (!album) continue;
  const key = 'a\u0000' + fold(album) + '\u0000' + fold(artist);
  if (seen.has(key)) continue;
  seen.add(key);
  out.push({key, item: it});
  if (out.length >= limit) break;
 }
 return out;
}
