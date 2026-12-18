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
};
const R = SEARCH_RULES;

export function normalize(s) {
  return String(s).toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '')
    .replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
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

// catalog: { artists, songs, albums, playlists }; source: 'all' or a source id.
// Every item has pop (0 to 30). Songs and albums have one src, artists have srcs[],
// playlists have src ('library' for the user's own) and songs[] (song ids).
export function search(catalog, query, source) {
  const ok = (it) => source === 'all' || (it.srcs ? it.srcs.includes(source) : it.src === source);
  const ranked = (list) => list.filter((x) => x.score > 0)
    .sort((a, b) => (b.score + b.pop) - (a.score + a.pop));
  const songs = ranked(catalog.songs.filter(ok).map((s) => ({ ...s, kind: 'song', score: Math.max(
    textScore(s.title, query),
    textScore(s.artist, query) ? R.songByArtist : 0,
    textScore(s.album, query) ? R.songByAlbum : 0) })));
  // Songs that matched on their own title drive the related artists and albums.
  const titleHits = songs.filter((s) => textScore(s.title, query) > 0);
  const hitAlbums = new Set(titleHits.map(s => s.album));
  const artists = ranked(catalog.artists.filter(ok).map((a) => ({ ...a, kind: 'artist', score: Math.max(
    textScore(a.name, query),
    titleHits.some((s) => s.artist.includes(a.name)) ? R.artistBySong : 0) })));
  const albums = ranked(catalog.albums.filter(ok).map((al) => ({ ...al, kind: 'album', score: Math.max(
    textScore(al.title, query),
    textScore(al.artist, query) ? R.albumByArtist : 0,
    hitAlbums.has(al.title) ? R.albumBySong : 0) })));
  const hitIds = new Set(songs.map((s) => s.id));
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
