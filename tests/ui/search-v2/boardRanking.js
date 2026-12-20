export const SEARCH_RULES = {
  exact: 100,        // whole name equals the query
  prefix: 80,        // name starts with the query
  wordStart: 60,     // a later word starts with the query
  contains: 40,      // query appears anywhere in the name
  songByArtist: 35,  // song matched only through its artist
  songByAlbum: 25,   // song matched only through its album
  albumByArtist: 35, // album matched only through its artist
  artistBySong: 30,  // artist matched only because they sing a matching song
  albumBySong: 30,   // album matched only because it holds a matching song
  playlistHit: 20,   // playlist matched only because it holds matching songs
  playlistPerHit: 5, // plus this per matching song, counted up to 3
  kindOrder: ['artist', 'song', 'album', 'playlist'], // tie break for the top result
  mergeSeconds: 2,   // same song without ISRC: lengths may differ by up to this
  defaultPrefer: ['apple', 'spotify', 'soundcloud', 'local'], // order of the sources
};
const R = SEARCH_RULES;

export function normalize(s) {
  return String(s).toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '')
    .replace(/[^a-z0-9]+/g, ' ').trim();
}

export function textScore(text, query) {
  const t = normalize(text), q = normalize(query);
  if (!q) return 0;
  if (t === q) return R.exact;
  if (t.startsWith(q)) return R.prefix;
  if ((' ' + t).includes(' ' + q)) return R.wordStart;
  if (t.includes(q)) return R.contains;
  return 0;
}

// The same recording on several services is one result.
// Same ISRC = same song. When either version has no ISRC: same normalized title and artist, and lengths within mergeSeconds.
export function sameSong(a, b) {
  if (a.isrc && b.isrc) return a.isrc === b.isrc;
  return normalize(a.title) === normalize(b.title) && normalize(a.artist) === normalize(b.artist) && Math.abs(a.len - b.len) <= R.mergeSeconds;
}

// prefer: the user's preferred source first, then the others in defaultPrefer order.
export function preferOrder(preferred) {
  return [preferred, ...R.defaultPrefer.filter((s) => s !== preferred)];
}

// songs: already scored. Each result keeps the preferred version's details (it plays from that one),
// lists every version in versions[] and srcs[] (preferred first), and takes the best score and pop of its versions.
export function mergeSongs(songs, prefer) {
  const groups = [];
  songs.forEach((s) => {
    const g = groups.find((x) => x.some((v) => sameSong(v, s)));
    if (g) g.push(s); else groups.push([s]);
  });
  return groups.map((vs) => {
    vs.sort((a, b) => prefer.indexOf(a.src) - prefer.indexOf(b.src));
    return { ...vs[0], versions: vs, srcs: vs.map((v) => v.src),
      score: Math.max(...vs.map((v) => v.score)), pop: Math.max(...vs.map((v) => v.pop)) };
  });
}

// catalog: { artists, songs, albums, playlists }; source: 'all' or a source id; preferred: the source to play merged songs from.
// Every item has pop (0 to 30). Songs and albums have one src, artists have srcs[],
// playlists have src ('library' for the user's own) and songs[] (song ids).
export function search(catalog, query, source, preferred = R.defaultPrefer[0]) {
  const ok = (it) => source === 'all' || (it.srcs ? it.srcs.includes(source) : it.src === source);
  const ranked = (list) => list.filter((x) => x.score > 0)
    .sort((a, b) => (b.score + b.pop) - (a.score + a.pop));
  const scored = catalog.songs.filter(ok).map((s) => ({ ...s, kind: 'song', score: Math.max(
    textScore(s.title, query),
    textScore(s.artist, query) ? R.songByArtist : 0,
    textScore(s.album, query) ? R.songByAlbum : 0) })).filter((s) => s.score > 0);
  const songs = ranked(mergeSongs(scored, preferOrder(preferred)));
  // Songs that matched on their own title drive the related artists and albums.
  const titleHits = scored.filter((s) => textScore(s.title, query) > 0);
  const artists = ranked(catalog.artists.filter(ok).map((a) => ({ ...a, kind: 'artist', score: Math.max(
    textScore(a.name, query),
    titleHits.some((s) => s.artist.includes(a.name)) ? R.artistBySong : 0) })));
  const albums = ranked(catalog.albums.filter(ok).map((al) => ({ ...al, kind: 'album', score: Math.max(
    textScore(al.title, query),
    textScore(al.artist, query) ? R.albumByArtist : 0,
    titleHits.some((s) => s.album === al.title) ? R.albumBySong : 0) })));
  const hitIds = new Set(scored.map((s) => s.id)); // every version counts as a hit
  // The user's own playlists ignore the source filter; their hits only count songs that passed it.
  const playlists = ranked(catalog.playlists.filter((p) => p.src === 'library' || ok(p)).map((p) => {
    const hits = p.songs.filter((id) => hitIds.has(id)).length;
    const byName = textScore(p.name, query);
    return { ...p, kind: 'playlist', hits,
      score: byName || (hits ? R.playlistHit + R.playlistPerHit * Math.min(hits, 3) : 0) };
  }));
  const yours = playlists.filter((p) => p.src === 'library');
  const others = playlists.filter((p) => p.src !== 'library');
  const all = [...artists, ...songs, ...albums, ...playlists];
  let top = null;
  all.forEach((x) => {
    if (!top) { top = x; return; }
    const d = (x.score + x.pop) - (top.score + top.pop);
    if (d > 0 || (d === 0 && R.kindOrder.indexOf(x.kind) < R.kindOrder.indexOf(top.kind))) top = x;
  });
  return { top, songs, artists, albums, yours, others,
    counts: { songs: songs.length, artists: artists.length, albums: albums.length, playlists: playlists.length } };
}

// How many cards fit in one row: used for the Artists, Playlists and Albums rows on the All tab.
export function cardsPerRow(contentWidth, minCard = 156, gap = 24) {
  return Math.max(1, Math.floor((contentWidth + gap) / (minCard + gap)));
}
