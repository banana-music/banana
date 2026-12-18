export const SEARCH_RULES = {
  exact: 100,        // whole name equals the query
  prefix: 96,        // name starts with the query; Apple's order breaks near-exact ties
  allWords: 80,      // every query word appears in the name, in another order or with other words between
  wordStart: 60,     // a later word starts with the query
  contains: 40,      // query appears anywhere in the name
  songByArtist: 35,  // song matched only through its artist
  songByAlbum: 25,   // song matched only through its album
  songByFields: 94,  // query words spread across the title and artist/album (e.g. title + artist)
  songByOtherFields: 60, // query words spread across artist and album without a title word
  albumByArtist: 35, // album matched only through its artist
  artistBySong: 30,  // artist matched only because they sing a matching song
  artistNamePartial: 30, // one or more query words match an artist name in a multi-word query
  albumByFields: 80, // query words spread across an album title and artist
  albumBySong: 30,   // album matched only because it holds a matching song
  playlistHit: 20,   // playlist matched only because it holds matching songs
  playlistPerHit: 5, // plus this per matching song, counted up to 3
  playlistNamePartial: 60, // some query words match a playlist name in a multi-word query
  kindOrder: ['artist', 'song', 'album', 'playlist'], // tie break for the top result
};
const R = SEARCH_RULES;

export function normalize(s) {
  return String(s).toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '')
    .replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
}

const words = s => normalize(s).split(' ').filter(Boolean);
const wordHit = (word, queryWord) => word === queryWord || word.startsWith(queryWord) || word.includes(queryWord);

function allWordsMatch(textWords, queryWords) {
  if (queryWords.length < 2 || textWords.length < queryWords.length) return false;
  const used = new Set();
  for (const q of queryWords) {
    let found = -1;
    for (let i = 0; i < textWords.length; i++) {
      if (!used.has(i) && wordHit(textWords[i], q)) { found = i; break; }
    }
    if (found < 0) return false;
    used.add(found);
  }
  return true;
}

/* Counts how many query words each field covers, in field priority order. A multi-word query may be spread across
   title, artist and album, and extra words only lower the coverage instead of removing the item from results. */
function wordsCovered(queryWords, fields) {
  const remaining = queryWords.slice();
  const counts = fields.map(() => 0);
  for (let f = 0; f < fields.length; f++) {
    const targetWords = words(fields[f] || '');
    const used = new Set();
    for (let q = 0; q < remaining.length; q++) {
      const word = remaining[q];
      if (!word) continue;
      let found = -1;
      for (let i = 0; i < targetWords.length; i++) {
        if (!used.has(i) && wordHit(targetWords[i], word)) { found = i; break; }
      }
      if (found >= 0) { used.add(found); counts[f]++; remaining[q] = ''; }
    }
  }
  return { counts, matched: counts.reduce((a, b) => a + b, 0), total: queryWords.length };
}

export function textScore(text, query) {
  const t = normalize(text), q = normalize(query);
  if (!q || !t) return 0;
  if (t === q) return R.exact;
  if (t.startsWith(q)) return R.prefix;
  if ((' ' + t).includes(' ' + q)) return R.wordStart;
  if (t.includes(q)) return R.contains;
  if (allWordsMatch(t.split(' '), words(query))) return R.allWords;
  return 0;
}

// catalog: { artists, songs, albums, playlists }; source: 'all' or a source id.
// Every item has pop (0 to 30): local play counts or the provider's shelf order (higher is earlier).
// Songs and albums have one src, artists have srcs[], playlists have src ('library' for the user's own) and songs[] (song ids).
export function search(catalog, query, source) {
  const ok = (it) => source === 'all' || (it.srcs ? it.srcs.includes(source) : it.src === source);
  const queryWords = words(query);
  const multi = queryWords.length > 1;
  const ranked = (list) => list.filter((x) => x.score > 0)
    .sort((a, b) => (b.score + b.pop) - (a.score + a.pop) || (b.pop || 0) - (a.pop || 0));
  const songs = ranked(catalog.songs.filter(ok).map((s) => {
    const titleScore = textScore(s.title, query);
    const artistScore = textScore(s.artist, query);
    const albumScore = textScore(s.album, query);
    let score = titleScore || (artistScore ? R.songByArtist : albumScore ? R.songByAlbum : 0);
    if (!score && multi) {
      const cover = wordsCovered(queryWords, [s.title, s.artist, s.album]);
      if (cover.matched > 0) {
        const base = cover.counts[0] > 0 ? R.songByFields : R.songByOtherFields;
        score = base * (cover.matched / cover.total);
      }
    }
    return { ...s, kind: 'song', score };
  }));
  // Songs whose own title matches the query (or any word of a multi-word query) drive related artists and albums.
  const titleHits = songs.filter((s) => textScore(s.title, query) > 0
    || (multi && wordsCovered(queryWords, [s.title]).matched > 0));
  const hitAlbums = new Set(titleHits.map((s) => s.album));
  const artists = ranked(catalog.artists.filter(ok).map((a) => {
    let score = textScore(a.name, query);
    if (titleHits.some((s) => (s.artist || '').includes(a.name))) score = Math.max(score, R.artistBySong);
    if (!score && multi) {
      const cover = wordsCovered(queryWords, [a.name]);
      if (cover.matched > 0) score = R.artistNamePartial * (cover.matched / cover.total);
    }
    return { ...a, kind: 'artist', score };
  }));
  const albums = ranked(catalog.albums.filter(ok).map((al) => {
    let score = textScore(al.title, query);
    if (textScore(al.artist, query)) score = Math.max(score, R.albumByArtist);
    if (hitAlbums.has(al.title)) score = Math.max(score, R.albumBySong);
    if (!score && multi) {
      const cover = wordsCovered(queryWords, [al.title, al.artist]);
      if (cover.matched > 0) {
        const base = cover.counts[0] > 0 ? R.albumByFields : R.albumByArtist;
        score = base * (cover.matched / cover.total);
      }
    }
    return { ...al, kind: 'album', score };
  }));
  const hitIds = new Set(songs.map((s) => s.id));
  // The user's own playlists ignore the source filter; their hits only count songs that passed it.
  const playlists = ranked(catalog.playlists.filter((p) => p.src === 'library' || ok(p)).map((p) => {
    const hits = p.songs.filter((id) => hitIds.has(id)).length;
    let byName = textScore(p.name, query);
    if (!byName && multi) {
      const cover = wordsCovered(queryWords, [p.name]);
      if (cover.matched > 0) byName = R.playlistNamePartial * (cover.matched / cover.total);
    }
    return { ...p, kind: 'playlist', hits,
      score: byName || (hits ? R.playlistHit + R.playlistPerHit * Math.min(hits, 3) : 0) };
  }));
  const yours = playlists.filter((p) => p.src === 'library');
  const others = playlists.filter((p) => p.src !== 'library');
  const all = [...artists, ...songs, ...albums, ...playlists];
  const better = (x, top) => {
    const d = (x.score + x.pop) - (top.score + top.pop);
    if (d !== 0) return d > 0;
    if ((x.pop || 0) !== (top.pop || 0)) return (x.pop || 0) > (top.pop || 0);
    return R.kindOrder.indexOf(x.kind) < R.kindOrder.indexOf(top.kind);
  };
  let top = null;
  all.forEach((x) => { if (!top || better(x, top)) top = x; });
  return { top, songs, artists, albums, yours, others,
    counts: { songs: songs.length, artists: artists.length, albums: albums.length, playlists: playlists.length } };
}

// How many cards fit in one row: used for the Artists, Playlists and Albums rows on the All tab.
export function cardsPerRow(contentWidth, minCard = 156, gap = 24) {
  return Math.max(1, Math.floor((contentWidth + gap) / (minCard + gap)));
}
